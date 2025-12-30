use crate::{
    bot,
    cli::Difficulty,
    deck::DeckConfig,
    game::{Action, Color, GameState, PendingChoice, PlayerId},
    proto::{ClientMsg, ServerMsg},
};
use anyhow::{bail, Context, Result};
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color as TColor, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph, Wrap},
    Terminal,
};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

pub fn run_singleplayer(
    bots: usize,
    seed: Option<u64>,
    difficulty: Difficulty,
    deck_cfg: DeckConfig,
) -> Result<()> {
    let player_count = 1 + bots;
    anyhow::ensure!(player_count >= 2 && player_count <= 6, "players must be 2-6");

    let seed = seed.unwrap_or(0x5EED);
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let deck = deck_cfg
        .build_shuffled_deck(&mut rng)
        .context("build deck")?;

    let mut names = Vec::with_capacity(player_count);
    names.push("You".to_string());
    for i in 0..bots {
        names.push(format!("Bot {}", i + 1));
    }

    let mut game = GameState::new(names, deck).context("create game")?;

    enable_raw_mode().context("enable raw mode")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen).context("enter alt screen")?;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend).context("init terminal")?;

    let res = run_loop_singleplayer(&mut terminal, &mut game, difficulty);

    disable_raw_mode().ok();
    execute!(terminal.backend_mut(), LeaveAlternateScreen).ok();
    terminal.show_cursor().ok();

    res
}

pub async fn run_multiplayer_client(stream: TcpStream, name: String) -> Result<()> {
    enable_raw_mode().context("enable raw mode")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen).context("enter alt screen")?;

    let backend = CrosstermBackend::new(stdout);
    let terminal = Terminal::new(backend).context("init terminal")?;

    let res = run_loop_multiplayer(terminal, stream, name).await;

    disable_raw_mode().ok();
    // try to restore
    // (terminal moved into async loop; we restore via raw stdout)
    let mut stdout = io::stdout();
    execute!(stdout, LeaveAlternateScreen).ok();

    res
}

struct UiState {
    selected_index: usize,
    show_help: bool,
    last_error: Option<String>,
}

fn run_loop_singleplayer(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    game: &mut GameState,
    difficulty: Difficulty,
) -> Result<()> {
    let mut ui = UiState {
        selected_index: 0,
        show_help: false,
        last_error: None,
    };

    loop {
        // Let bots act until it's the human's turn / pending human choice.
        pump_bots(game, difficulty)?;

        terminal
            .draw(|frame| render(frame.area(), frame, game, &ui, Mode::Singleplayer))
            .context("draw")?;

        if game.game_over {
            if event::poll(Duration::from_millis(250))? {
                if let Event::Key(k) = event::read()? {
                    if matches!(k.code, KeyCode::Char('q') | KeyCode::Esc) {
                        break;
                    }
                }
            }
            continue;
        }

        if !event::poll(Duration::from_millis(200))? {
            continue;
        }

        let Event::Key(key) = event::read()? else {
            continue;
        };

        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            break;
        }

        if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
            break;
        }

        if let Err(e) = handle_key(game, &mut ui, key, Mode::Singleplayer) {
            ui.last_error = Some(e.to_string());
        }
    }

    Ok(())
}

async fn run_loop_multiplayer(
    mut terminal: Terminal<CrosstermBackend<io::Stdout>>,
    stream: TcpStream,
    name: String,
) -> Result<()> {
    let (mut r, mut w) = stream.into_split();
    send_client(&mut w, &ClientMsg::Hello { name }).await?;

    let mut you: Option<PlayerId> = None;
    let mut game: Option<GameState> = None;
    let mut ui = UiState {
        selected_index: 0,
        show_help: false,
        last_error: None,
    };

    let mut buf = Vec::new();

    loop {
        // Pull all pending net updates quickly.
        while tokio::time::timeout(Duration::from_millis(1), read_any(&mut r, &mut buf)).await
            .is_ok()
        {
            let msg: ServerMsg = bincode::deserialize(&buf)?;
            match msg {
                ServerMsg::Welcome { you: pid } => {
                    you = Some(pid);
                }
                ServerMsg::State(state) => {
                    game = Some(state);
                    // keep selection in range
                    if let Some(g) = &game {
                        let me = you.unwrap_or(PlayerId(0)).0 as usize;
                        if me < g.hands.len() {
                            ui.selected_index = ui.selected_index.min(g.hands[me].len().saturating_sub(1));
                        }
                    }
                }
                ServerMsg::Error { message } => {
                    ui.last_error = Some(message);
                }
            }
        }

        let Some(g) = &game else {
            terminal.draw(|f| {
                let block = Block::default().borders(Borders::ALL).title("Connecting...");
                f.render_widget(Paragraph::new("Waiting for server...").block(block), f.area());
            })?;
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };

        terminal.draw(|frame| render(frame.area(), frame, g, &ui, Mode::Multiplayer { you }))?;

        if !event::poll(Duration::from_millis(50))? {
            continue;
        }

        let Event::Key(key) = event::read()? else {
            continue;
        };

        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            break;
        }

        if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
            break;
        }

        // Host can start by pressing 's'.
        if key.code == KeyCode::Char('s') {
            let _ = send_client(&mut w, &ClientMsg::Start).await;
            continue;
        }

        // Convert key into game action and send.
        if let Some(pid) = you {
            if let Some(action) = key_to_action(g, pid, &mut ui, key)? {
                let _ = send_client(&mut w, &ClientMsg::Action(action)).await;
            }
        }
    }

    Ok(())
}

#[derive(Clone, Copy)]
enum Mode {
    Singleplayer,
    Multiplayer { you: Option<PlayerId> },
}

fn pump_bots(game: &mut GameState, difficulty: Difficulty) -> Result<()> {
    loop {
        if game.game_over {
            return Ok(());
        }

        // If a choice is pending, only that player can act.
        if let Some(choice) = &game.pending_choice {
            let pid = match choice {
                PendingChoice::ChooseColor { player }
                | PendingChoice::ChooseSwapTarget { player }
                | PendingChoice::ChooseRouletteColor { player } => *player,
            };

            if pid == PlayerId(0) {
                return Ok(());
            }

            let a = bot::choose_action(game, pid, difficulty);
            game.apply(pid, a)?;
            continue;
        }

        if game.current_player_id() == PlayerId(0) {
            return Ok(());
        }

        let pid = game.current_player_id();
        let a = bot::choose_action(game, pid, difficulty);
        game.apply(pid, a)?;
    }
}

fn handle_key(game: &mut GameState, ui: &mut UiState, key: KeyEvent, mode: Mode) -> Result<()> {
    match mode {
        Mode::Singleplayer => {
            if let Some(action) = key_to_action(game, PlayerId(0), ui, key)? {
                game.apply(PlayerId(0), action)?;
            }
        }
        Mode::Multiplayer { .. } => bail!("unexpected"),
    }
    Ok(())
}

fn key_to_action(game: &GameState, you: PlayerId, ui: &mut UiState, key: KeyEvent) -> Result<Option<Action>> {
    // Help overlay
    if key.code == KeyCode::Char('?') {
        ui.show_help = !ui.show_help;
        return Ok(None);
    }

    // UNO call any time
    if key.code == KeyCode::Char('u') || key.code == KeyCode::Char('U') {
        return Ok(Some(Action::CallUno));
    }

    if let Some(choice) = &game.pending_choice {
        match choice {
            PendingChoice::ChooseColor { player } if *player == you => {
                if let Some(color) = key_to_color(key.code) {
                    return Ok(Some(Action::ChooseColor { color }));
                }
                return Ok(None);
            }
            PendingChoice::ChooseRouletteColor { player } if *player == you => {
                if let Some(color) = key_to_color(key.code) {
                    return Ok(Some(Action::ChooseColor { color }));
                }
                return Ok(None);
            }
            PendingChoice::ChooseSwapTarget { player } if *player == you => {
                if let Some(t) = key_to_player_index(key.code) {
                    if let Some(target) = game.players.get(t).map(|p| p.id) {
                        return Ok(Some(Action::ChooseSwapTarget { target }));
                    }
                }
                return Ok(None);
            }
            _ => return Ok(None),
        }
    }

    let me = you.0 as usize;
    let hand_len = game.hands.get(me).map(|h| h.len()).unwrap_or(0);

    match key.code {
        KeyCode::Left | KeyCode::Char('h') => {
            ui.selected_index = ui.selected_index.saturating_sub(1);
        }
        KeyCode::Right | KeyCode::Char('l') => {
            ui.selected_index = ui.selected_index.saturating_add(1);
        }
        KeyCode::Char('d') => {
            return Ok(Some(Action::Draw));
        }
        KeyCode::Enter => {
            if game.current_player_id() != you {
                return Ok(None);
            }
            if ui.selected_index < hand_len {
                return Ok(Some(Action::Play {
                    hand_index: ui.selected_index,
                }));
            }
        }
        _ => {}
    }

    Ok(None)
}

fn render(area: Rect, frame: &mut ratatui::Frame, game: &GameState, ui: &UiState, mode: Mode) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(9),
        ])
        .split(area);

    render_header(frame, chunks[0], game, ui, mode);
    render_center(frame, chunks[1], game, ui);
    render_hand(frame, chunks[2], game, ui, mode);

    if ui.show_help {
        let block = Block::default()
            .borders(Borders::ALL)
            .title("Help")
            .style(Style::default().bg(TColor::Black));
        let text = vec![
            Line::from("Keys:"),
            Line::from("  ←/→ or h/l : select card"),
            Line::from("  Enter      : play selected"),
            Line::from("  d          : draw (or take stack penalty)"),
            Line::from("  u          : call/call-out UNO (any time)"),
            Line::from("  r/g/b/y    : choose wild/roulette color"),
            Line::from("  1-6        : choose swap target"),
            Line::from("  s          : start (host only)"),
            Line::from("  ?          : toggle this help"),
            Line::from("  q / Esc    : quit"),
        ];
        let p = Paragraph::new(text)
            .block(block)
            .wrap(Wrap { trim: true });

        let popup = centered_rect(70, 70, area);
        frame.render_widget(p, popup);
    }

    if let Some(err) = &ui.last_error {
        let block = Block::default().borders(Borders::ALL).title("Error");
        let p = Paragraph::new(err.clone())
            .block(block)
            .style(Style::default().fg(TColor::Red));
        let popup = centered_rect(60, 20, area);
        frame.render_widget(p, popup);
    }
}

fn render_header(frame: &mut ratatui::Frame, area: Rect, game: &GameState, _ui: &UiState, mode: Mode) {
    let title = if game.game_over {
        "UNO No Mercy — Game Over"
    } else {
        "UNO No Mercy"
    };

    let turn = game.players[game.current_player].name.clone();
    let color = game.top.current_color.or_else(|| game.top.card.color());
    let stacking = if game.stacking.active {
        format!(" | STACK +{} (min +{})", game.stacking.total, game.stacking.min)
    } else {
        "".to_string()
    };

    let mode_text = match mode {
        Mode::Singleplayer => "Local",
        Mode::Multiplayer { .. } => "LAN",
    };

    let line = Line::from(vec![
        Span::styled(title, Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(format!("  |  {mode_text}")),
        Span::raw("  |  Turn: "),
        Span::styled(turn, Style::default().fg(TColor::Cyan)),
        Span::raw("  |  Top: "),
        Span::styled(game.top.card.short_name(), Style::default().fg(TColor::Magenta)),
        Span::raw("  |  Color: "),
        Span::styled(
            color.map(|c| c.to_string()).unwrap_or("None".into()),
            Style::default().fg(color_to_tui(color)),
        ),
        Span::raw(stacking),
        Span::raw("  |  ?=Help"),
    ]);

    let block = Block::default().borders(Borders::ALL);
    frame.render_widget(Paragraph::new(line).block(block), area);
}

fn render_center(frame: &mut ratatui::Frame, area: Rect, game: &GameState, _ui: &UiState) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(28), Constraint::Min(10)])
        .split(area);

    // Player list
    let items: Vec<ListItem> = game
        .players
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let cards = game.hands[i].len();
            let status = if p.knocked_out {
                "(OUT)"
            } else if cards == 1 {
                if p.uno_called { "(UNO)" } else { "(UNO?)" }
            } else {
                ""
            };
            ListItem::new(Line::from(vec![Span::raw(format!(
                "{}: {} cards {status}",
                p.name, cards
            ))]))
        })
        .collect();

    let block = Block::default().borders(Borders::ALL).title("Players");
    frame.render_widget(List::new(items).block(block), cols[0]);

    // Log + status
    let mut lines: Vec<Line> = Vec::new();

    if let Some(choice) = &game.pending_choice {
        lines.push(Line::from(Span::styled(
            format!("Pending: {}", pending_text(game, choice)),
            Style::default().fg(TColor::Yellow).add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(""));
    }

    let log_tail = game.log.iter().rev().take(12).rev();
    for msg in log_tail {
        lines.push(Line::from(msg.clone()));
    }

    let block = Block::default().borders(Borders::ALL).title("Log");
    frame.render_widget(
        Paragraph::new(lines).block(block).wrap(Wrap { trim: true }),
        cols[1],
    );
}

fn render_hand(frame: &mut ratatui::Frame, area: Rect, game: &GameState, ui: &UiState, mode: Mode) {
    let you = match mode {
        Mode::Singleplayer => Some(PlayerId(0)),
        Mode::Multiplayer { you } => you,
    };
    let Some(you) = you else {
        let block = Block::default().borders(Borders::ALL).title("Hand");
        frame.render_widget(Paragraph::new("Waiting...").block(block), area);
        return;
    };

    let me = you.0 as usize;
    let hand = game.hands.get(me).map(|h| &h[..]).unwrap_or(&[]);

    let mut spans: Vec<Span> = Vec::new();
    for (i, card) in hand.iter().enumerate() {
        let selected = i == ui.selected_index;
        let style = Style::default()
            .fg(card_to_tui(card))
            .add_modifier(if selected { Modifier::REVERSED } else { Modifier::empty() });

        spans.push(Span::styled(format!(" [{}] ", card.short_name()), style));
    }

    let hint = if hand.is_empty() {
        "".to_string()
    } else {
        format!(
            "Selected: {}",
            hand[ui.selected_index.min(hand.len() - 1)].short_name()
        )
    };

    let block = Block::default().borders(Borders::ALL).title(hint);
    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}

fn pending_text(game: &GameState, choice: &PendingChoice) -> String {
    match choice {
        PendingChoice::ChooseColor { player } => {
            let name = game
                .player_index(*player)
                .map(|i| game.players[i].name.clone())
                .unwrap_or_else(|| "?".into());
            format!("{name} choose color (r/g/b/y)")
        }
        PendingChoice::ChooseRouletteColor { player } => {
            let name = game
                .player_index(*player)
                .map(|i| game.players[i].name.clone())
                .unwrap_or_else(|| "?".into());
            format!("{name} choose roulette color (r/g/b/y)")
        }
        PendingChoice::ChooseSwapTarget { player } => {
            let name = game
                .player_index(*player)
                .map(|i| game.players[i].name.clone())
                .unwrap_or_else(|| "?".into());
            format!("{name} choose swap target (1-6)")
        }
    }
}

fn key_to_color(code: KeyCode) -> Option<Color> {
    match code {
        KeyCode::Char('r') => Some(Color::Red),
        KeyCode::Char('y') => Some(Color::Yellow),
        KeyCode::Char('g') => Some(Color::Green),
        KeyCode::Char('b') => Some(Color::Blue),
        _ => None,
    }
}

fn key_to_player_index(code: KeyCode) -> Option<usize> {
    match code {
        KeyCode::Char('1') => Some(0),
        KeyCode::Char('2') => Some(1),
        KeyCode::Char('3') => Some(2),
        KeyCode::Char('4') => Some(3),
        KeyCode::Char('5') => Some(4),
        KeyCode::Char('6') => Some(5),
        _ => None,
    }
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

fn color_to_tui(color: Option<Color>) -> TColor {
    match color {
        Some(Color::Red) => TColor::Red,
        Some(Color::Yellow) => TColor::Yellow,
        Some(Color::Green) => TColor::Green,
        Some(Color::Blue) => TColor::Blue,
        None => TColor::Gray,
    }
}

fn card_to_tui(card: &crate::game::Card) -> TColor {
    match card.color() {
        Some(Color::Red) => TColor::Red,
        Some(Color::Yellow) => TColor::Yellow,
        Some(Color::Green) => TColor::Green,
        Some(Color::Blue) => TColor::Blue,
        None => TColor::Magenta,
    }
}

async fn send_client<W: AsyncWriteExt + Unpin>(w: &mut W, msg: &ClientMsg) -> Result<()> {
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
