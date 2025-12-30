use uno::{deck::DeckConfig, game::{Action, Card, Color, GameState, PlayerId, WildKind, UNO_PENALTY}};
use rand_chacha::ChaCha8Rng;
use rand::SeedableRng;

fn seeded_deck(seed: u64) -> Vec<Card> {
    let cfg = DeckConfig::no_mercy_default();
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    cfg.build_shuffled_deck(&mut rng).unwrap()
}

#[test]
fn uno_false_call_penalizes_caller() {
    let deck = seeded_deck(1);
    let mut game = GameState::new(vec!["A".into(), "B".into()], deck).unwrap();

    let before = game.hands[0].len();
    game.apply(PlayerId(0), Action::CallUno).unwrap();
    assert_eq!(game.hands[0].len(), before + UNO_PENALTY);
}

#[test]
fn uno_callout_penalizes_all_eligible_players() {
    // tiny deterministic setup
    let mut game = GameState::new(
        vec!["A".into(), "B".into(), "C".into()],
        seeded_deck(2),
    )
    .unwrap();

    // Force B and C to 1 card and not called.
    game.hands[1].truncate(1);
    game.hands[2].truncate(1);
    game.players[1].uno_called = false;
    game.players[2].uno_called = false;

    let b_before = game.hands[1].len();
    let c_before = game.hands[2].len();

    game.apply(PlayerId(0), Action::CallUno).unwrap();

    assert_eq!(game.hands[1].len(), b_before + UNO_PENALTY);
    assert_eq!(game.hands[2].len(), c_before + UNO_PENALTY);
}

#[test]
fn stacking_requires_equal_or_higher_draw() {
    // Setup a minimal deterministic situation.
    // We'll directly craft state by starting a game then forcing the visible top.
    let mut game = GameState::new(vec!["A".into(), "B".into()], seeded_deck(3)).unwrap();

    game.current_player = 0;
    game.top.card = Card::Draw { color: Color::Red, amount: 2 };
    game.top.current_color = Some(Color::Red);

    // Give player 0 a +4 and play it.
    game.hands[0] = vec![Card::Draw { color: Color::Red, amount: 4 }];
    game.apply(PlayerId(0), Action::Play { hand_index: 0 }).unwrap();

    assert!(game.stacking.active);
    assert_eq!(game.stacking.total, 4);
    assert_eq!(game.stacking.min, 4);

    // Player 1 cannot stack with +2.
    game.hands[1] = vec![Card::Draw { color: Color::Green, amount: 2 }];
    assert!(game.apply(PlayerId(1), Action::Play { hand_index: 0 }).is_err());
}

#[test]
fn wild_reverse_draw4_two_players_draws_self() {
    let mut game = GameState::new(vec!["A".into(), "B".into()], seeded_deck(4)).unwrap();

    game.current_player = 0;
    game.hands[0] = vec![Card::Wild { kind: WildKind::ReverseDraw4 }];

    let before = game.hands[0].len();
    game.apply(PlayerId(0), Action::Play { hand_index: 0 }).unwrap();

    // Played card removed, then drew 4.
    assert_eq!(game.hands[0].len(), before - 1 + 4);
}
