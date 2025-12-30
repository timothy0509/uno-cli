use crate::{
    bot,
    cli::Difficulty,
    deck::DeckConfig,
    game::{GameState, PlayerId},
    proto::{ClientMsg, ServerMsg},
};
use anyhow::{bail, Context, Result};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use std::{
    collections::HashMap,
    net::SocketAddr,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time,
};


pub async fn host(
    bind: SocketAddr,
    name: String,
    max_players: usize,
    bots: usize,
    seed: Option<u64>,
    deck_cfg: DeckConfig,
) -> Result<()> {
    anyhow::ensure!(max_players >= 2 && max_players <= 6, "max players must be 2-6");
    anyhow::ensure!(bots <= max_players.saturating_sub(1), "too many bots");

    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| format!("bind {bind}"))?;
    tracing::info!("Hosting lobby on {bind}");

    // Host is always player 0.
    let mut lobby_names: Vec<Option<String>> = vec![None; max_players];
    lobby_names[0] = Some(name);

    let (tx, mut rx) = mpsc::unbounded_channel::<HostEvent>();

    let mut clients: HashMap<PlayerId, ClientHandle> = HashMap::new();

    // Spawn accept loop.
    let tx_accept = tx.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, addr)) = listener.accept().await else {
                break;
            };
            let _ = tx_accept.send(HostEvent::Incoming { stream, addr });
        }
    });

    let mut game: Option<GameState> = None;

    let mut last_broadcast = Instant::now();

    loop {
        // periodic broadcast if game running
        if let Some(g) = &game {
            if last_broadcast.elapsed() > Duration::from_millis(200) {
                broadcast_state(g, &mut clients).await;
                last_broadcast = Instant::now();
            }
        }

        tokio::select! {
            maybe = rx.recv() => {
                let Some(ev) = maybe else { break; };
                match ev {
                    HostEvent::Incoming { stream, addr } => {
                        match accept_client(stream, addr, &mut lobby_names, tx.clone()).await {
                            Ok((pid, handle)) => {
                                clients.insert(pid, handle);
                                tracing::info!("client joined: {:?}", pid);

                                // Immediately sync lobby state if game started.
                                if let Some(g) = &game {
                                    let _ = send_msg(&clients[&pid], &ServerMsg::State(g.clone())).await;
                                }
                            }
                            Err(e) => {
                                tracing::warn!("reject client: {e:#}");
                            }
                        }
                    }
                    HostEvent::Disconnected { player } => {
                        clients.remove(&player);
                        lobby_names[player.0 as usize] = None;
                        tracing::info!("client disconnected: {:?}", player);
                    }
                    HostEvent::Message { player, msg } => {
                        match msg {
                            ClientMsg::Start => {
                                if player != PlayerId(0) {
                                    if let Some(handle) = clients.get(&player) {
                                        let _ = send_msg(handle, &ServerMsg::Error { message: "Only host can start".into() }).await;
                                    }
                                    continue;
                                }

                                if game.is_some() {
                                    continue;
                                }

                                // Prepare final player list.
                                let mut names: Vec<String> = lobby_names
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, n)| n.clone().map(|name| (i, name)))
                                    .map(|(_, name)| name)
                                    .collect();

                                // Fill empty seats with bots, if requested.
                                let mut bot_count = 0;
                                for i in 0..max_players {
                                    if names.len() >= max_players { break; }
                                    if lobby_names[i].is_none() && bot_count < bots {
                                        names.push(format!("Bot {}", bot_count+1));
                                        bot_count += 1;
                                    }
                                }

                                if names.len() < 2 {
                                    if let Some(handle) = clients.get(&player) {
                                        let _ = send_msg(handle, &ServerMsg::Error { message: "Need at least 2 players".into() }).await;
                                    }
                                    continue;
                                }

                                let seed = seed.unwrap_or(0x5EED);
                                let mut rng = ChaCha8Rng::seed_from_u64(seed);
                                let deck = match deck_cfg.build_shuffled_deck(&mut rng) {
                                    Ok(d) => d,
                                    Err(e) => {
                                        tracing::error!("deck build: {e:#}");
                                        continue;
                                    }
                                };

                                let g = GameState::new(names, deck).context("start game")?;
                                game = Some(g);
                                broadcast_state(game.as_ref().unwrap(), &mut clients).await;
                            }
                            ClientMsg::Action(action) => {
                                let Some(g) = &mut game else {
                                    continue;
                                };
                                let res = g.apply(player, action);
                                if let Err(e) = res {
                                    if let Some(handle) = clients.get(&player) {
                                        let _ = send_msg(handle, &ServerMsg::Error { message: e.to_string() }).await;
                                    }
                                }

                                // Pump bots on server (bots occupy last seats after humans).
                                pump_server_bots(g, max_players, bots).await;
                                broadcast_state(g, &mut clients).await;
                            }
                            ClientMsg::Hello { .. } => {}
                        }
                    }
                }
            }
            _ = time::sleep(Duration::from_millis(50)) => {}
        }

        // Host controls for starting the game from server terminal.
        // (Optional later: attach server-side TUI)
    }

    Ok(())
}

pub async fn join(addr: SocketAddr, name: String) -> Result<()> {
    let stream = TcpStream::connect(addr)
        .await
        .with_context(|| format!("connect {addr}"))?;

    crate::tui::run_multiplayer_client(stream, name).await
}

#[derive(Debug)]
enum HostEvent {
    Incoming { stream: TcpStream, addr: SocketAddr },
    Disconnected { player: PlayerId },
    Message { player: PlayerId, msg: ClientMsg },
}

#[derive(Debug)]
struct ClientHandle {
    sender: mpsc::UnboundedSender<ServerMsg>,
}

async fn accept_client(
    stream: TcpStream,
    addr: SocketAddr,
    lobby: &mut [Option<String>],
    tx: mpsc::UnboundedSender<HostEvent>,
) -> Result<(PlayerId, ClientHandle)> {
    let (mut r, mut w) = stream.into_split();

    let mut buf = Vec::new();
    read_any(&mut r, &mut buf).await?;
    let msg: ClientMsg = bincode::deserialize(&buf)?;

    let name = match msg {
        ClientMsg::Hello { name } => name,
        _ => bail!("expected hello"),
    };

    let slot = lobby
        .iter()
        .position(|s| s.is_none())
        .ok_or_else(|| anyhow::anyhow!("lobby full"))?;

    lobby[slot] = Some(name);
    let player = PlayerId(slot as u8);

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ServerMsg>();

    // writer task
    let writer = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if send_server(&mut w, &msg).await.is_err() {
                break;
            }
        }
    });

    // reader task
    let tx_read = tx.clone();
    tokio::spawn(async move {
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let res = read_any(&mut r, &mut buf).await;
            let Ok(()) = res else {
                let _ = tx_read.send(HostEvent::Disconnected { player });
                break;
            };

            let Ok(msg) = bincode::deserialize::<ClientMsg>(&buf) else {
                continue;
            };

            let _ = tx_read.send(HostEvent::Message { player, msg });
        }
    });

    // send welcome
    out_tx.send(ServerMsg::Welcome { you: player }).ok();

    // avoid unused warning
    let _ = (writer, addr);

    Ok((player, ClientHandle { sender: out_tx }))
}

async fn broadcast_state(state: &GameState, clients: &mut HashMap<PlayerId, ClientHandle>) {
    for (_, h) in clients.iter_mut() {
        let _ = h.sender.send(ServerMsg::State(state.clone()));
    }
}

async fn send_msg(handle: &ClientHandle, msg: &ServerMsg) -> Result<()> {
    handle
        .sender
        .send(msg.clone())
        .map_err(|_| anyhow::anyhow!("send failed"))?;
    Ok(())
}

async fn pump_server_bots(game: &mut GameState, max_players: usize, bots: usize) {
    // Bots occupy the last `bots` active players seats among max_players.
    // This is a convenience mapping; the actual names were inserted at start.

    let bot_start = max_players.saturating_sub(bots);

    loop {
        if game.game_over {
            break;
        }

        // If a choice is pending, only that player can act.
        if let Some(choice) = &game.pending_choice {
            let pid = match choice {
                crate::game::PendingChoice::ChooseColor { player }
                | crate::game::PendingChoice::ChooseSwapTarget { player }
                | crate::game::PendingChoice::ChooseRouletteColor { player } => *player,
            };

            if (pid.0 as usize) < bot_start {
                break;
            }

            let action = bot::choose_action(game, pid, Difficulty::Normal);
            let _ = game.apply(pid, action);
            continue;
        }

        let pid = game.current_player_id();
        if (pid.0 as usize) < bot_start {
            break;
        }

        let action = bot::choose_action(game, pid, Difficulty::Normal);
        let _ = game.apply(pid, action);
    }
}

async fn send_server<W: AsyncWriteExt + Unpin>(w: &mut W, msg: &ServerMsg) -> Result<()> {
    let bytes = bincode::serialize(msg)?;
    let len = (bytes.len() as u32).to_be_bytes();
    w.write_all(&len).await?;
    w.write_all(&bytes).await?;
    Ok(())
}

async fn read_any<R: AsyncReadExt + Unpin>(r: &mut R, buf: &mut Vec<u8>) -> Result<()> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    buf.resize(len, 0);
    r.read_exact(buf).await?;
    Ok(())
}
