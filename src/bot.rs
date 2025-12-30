use crate::cli::Difficulty;
use crate::game::{Action, Card, Color, GameState, PendingChoice, PlayerId};

pub fn choose_action(game: &GameState, bot: PlayerId, difficulty: Difficulty) -> Action {
    let bot_index = game.player_index(bot).expect("bot exists");

    if let Some(choice) = &game.pending_choice {
        return match *choice {
            PendingChoice::ChooseColor { player } if player == bot => Action::ChooseColor {
                color: choose_color(game, bot_index, difficulty),
            },
            PendingChoice::ChooseRouletteColor { player } if player == bot => Action::ChooseColor {
                color: choose_color(game, bot_index, difficulty),
            },
            PendingChoice::ChooseSwapTarget { player } if player == bot => {
                let target = choose_swap_target(game, bot_index);
                Action::ChooseSwapTarget { target }
            }
            _ => Action::CallUno,
        };
    }

    // Optional UNO opportunism: if anyone is eligible, call UNO.
    let someone_eligible = game
        .players
        .iter()
        .enumerate()
        .any(|(i, p)| !p.knocked_out && game.hands[i].len() == 1 && !p.uno_called);
    if someone_eligible {
        return Action::CallUno;
    }

    if game.current_player_id() != bot {
        // Out-of-turn: noop becomes call-uno (harmless if someone eligible).
        return Action::CallUno;
    }

    let legal = game.legal_moves_for(bot_index);
    if legal.is_empty() {
        return Action::Draw;
    }

    match difficulty {
        Difficulty::Easy => Action::Play {
            hand_index: legal[0],
        },
        Difficulty::Normal | Difficulty::Hard => {
            let (idx, _) = legal
                .into_iter()
                .map(|i| {
                    let card = game.hands[bot_index][i];
                    let score = score_card(game, bot_index, card, difficulty);
                    (i, score)
                })
                .max_by_key(|(_, s)| *s)
                .unwrap();

            Action::Play { hand_index: idx }
        }
    }
}

fn score_card(game: &GameState, bot_index: usize, card: Card, difficulty: Difficulty) -> i32 {
    let mut score = 0;

    // Prefer shedding more cards via discard-all.
    if let Card::DiscardAll { color } = card {
        let extras = game.hands[bot_index]
            .iter()
            .filter(|c| c.color() == Some(color))
            .count();
        score += (extras as i32) * 5;
    }

    if card.draw_amount().is_some() {
        score += 10;
    }

    match card {
        Card::Skip { .. } | Card::Reverse { .. } | Card::SkipEveryone { .. } => score += 6,
        _ => {}
    }

    // Hard: prefer maintaining dominant color.
    if matches!(difficulty, Difficulty::Hard) {
        score += match card.color() {
            Some(color) => count_color(game, bot_index, color) as i32,
            None => 2,
        };
    }

    score
}

fn count_color(game: &GameState, bot_index: usize, color: Color) -> usize {
    game.hands[bot_index]
        .iter()
        .filter(|c| c.color() == Some(color))
        .count()
}

fn choose_color(game: &GameState, bot_index: usize, difficulty: Difficulty) -> Color {
    let mut best = Color::Red;
    let mut best_count = 0;

    for color in Color::all() {
        let count = count_color(game, bot_index, color);
        if count > best_count {
            best_count = count;
            best = color;
        }
    }

    if matches!(difficulty, Difficulty::Easy) && best_count == 0 {
        return Color::Red;
    }

    best
}

fn choose_swap_target(game: &GameState, bot_index: usize) -> PlayerId {
    // Pick the opponent with the fewest cards (most dangerous).
    let mut best: Option<(usize, usize)> = None;

    for (i, p) in game.players.iter().enumerate() {
        if i == bot_index || p.knocked_out {
            continue;
        }
        let count = game.hands[i].len();
        match best {
            None => best = Some((i, count)),
            Some((_, best_count)) if count < best_count => best = Some((i, count)),
            _ => {}
        }
    }

    let idx = best.map(|(i, _)| i).unwrap_or_else(|| {
        (bot_index + 1) % game.players.len()
    });
    game.players[idx].id
}
