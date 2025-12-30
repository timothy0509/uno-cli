use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Color {
    Red,
    Yellow,
    Green,
    Blue,
}

impl Color {
    pub fn all() -> [Color; 4] {
        [Color::Red, Color::Yellow, Color::Green, Color::Blue]
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Color::Red => write!(f, "Red"),
            Color::Yellow => write!(f, "Yellow"),
            Color::Green => write!(f, "Green"),
            Color::Blue => write!(f, "Blue"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WildKind {
    ReverseDraw4,
    Draw6,
    Draw10,
    ColorRoulette,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Card {
    Number { color: Color, number: u8 },

    Skip { color: Color },
    Reverse { color: Color },

    /// Draw cards. `amount` is one of {2,4} for colored, {6,10} for wild.
    Draw { color: Color, amount: u8 },

    DiscardAll { color: Color },
    SkipEveryone { color: Color },

    Wild { kind: WildKind },
}

impl Card {
    pub fn color(&self) -> Option<Color> {
        match *self {
            Card::Number { color, .. }
            | Card::Skip { color }
            | Card::Reverse { color }
            | Card::Draw { color, .. }
            | Card::DiscardAll { color }
            | Card::SkipEveryone { color } => Some(color),
            Card::Wild { .. } => None,
        }
    }

    pub fn is_action(&self) -> bool {
        !matches!(self, Card::Number { .. })
    }

    pub fn draw_amount(&self) -> Option<u8> {
        match *self {
            Card::Draw { amount, .. } => Some(amount),
            Card::Wild { kind } => match kind {
                WildKind::ReverseDraw4 => Some(4),
                WildKind::Draw6 => Some(6),
                WildKind::Draw10 => Some(10),
                WildKind::ColorRoulette => None,
            },
            _ => None,
        }
    }

    pub fn short_name(&self) -> String {
        match *self {
            Card::Number { color, number } => format!("{color} {number}"),
            Card::Skip { color } => format!("{color} Skip"),
            Card::Reverse { color } => format!("{color} Reverse"),
            Card::Draw { color, amount } => format!("{color} +{amount}"),
            Card::DiscardAll { color } => format!("{color} Discard All"),
            Card::SkipEveryone { color } => format!("{color} Skip Everyone"),
            Card::Wild { kind } => match kind {
                WildKind::ReverseDraw4 => "Wild Reverse +4".to_string(),
                WildKind::Draw6 => "Wild +6".to_string(),
                WildKind::Draw10 => "Wild +10".to_string(),
                WildKind::ColorRoulette => "Wild Color Roulette".to_string(),
            },
        }
    }

    pub fn can_be_played_on(&self, top: &TopCard, stacking: &StackingState) -> bool {
        if stacking.active {
            // During stacking: only draw cards that are >= the last played draw value.
            let Some(amount) = self.draw_amount() else {
                return false;
            };
            return amount >= stacking.min;
        }

        match *self {
            Card::Wild { .. } => true,
            _ => {
                let current_color = top.current_color.or_else(|| top.card.color());
                if let Some(color) = self.color() {
                    if Some(color) == current_color {
                        return true;
                    }
                }

                // match number/symbol.
                match (*self, top.card) {
                    (Card::Number { number: a, .. }, Card::Number { number: b, .. }) => a == b,
                    (Card::Skip { .. }, Card::Skip { .. }) => true,
                    (Card::Reverse { .. }, Card::Reverse { .. }) => true,
                    (Card::Draw { amount: a, .. }, Card::Draw { amount: b, .. }) => a == b,
                    (Card::DiscardAll { .. }, Card::DiscardAll { .. }) => true,
                    (Card::SkipEveryone { .. }, Card::SkipEveryone { .. }) => true,
                    // Wilds match nothing via symbol rules.
                    _ => false,
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlayerId(pub u8);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub knocked_out: bool,
    pub uno_called: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Clockwise,
    CounterClockwise,
}

impl Direction {
    pub fn flip(self) -> Direction {
        match self {
            Direction::Clockwise => Direction::CounterClockwise,
            Direction::CounterClockwise => Direction::Clockwise,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopCard {
    pub card: Card,
    /// For Discard All, extra discarded cards are stacked “under” it.
    pub under: Vec<Card>,
    /// Current active color (for wilds / roulette resolution)
    pub current_color: Option<Color>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StackingState {
    pub active: bool,
    pub total: u16,
    pub min: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameState {
    pub players: Vec<Player>,
    pub hands: Vec<Vec<Card>>,

    pub draw_pile: Vec<Card>,
    pub discard_pile: Vec<Card>,
    pub knocked_out_pile: Vec<Card>,

    pub top: TopCard,

    pub current_player: usize,
    pub direction: Direction,

    pub stacking: StackingState,

    /// If the current player must resolve a choice before proceeding.
    pub pending_choice: Option<PendingChoice>,

    pub game_over: bool,
    pub winner: Option<PlayerId>,

    /// Event log strings for clients/TUI (kept short; server can truncate).
    pub log: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PendingChoice {
    ChooseColor { player: PlayerId },
    ChooseSwapTarget { player: PlayerId },
    ChooseRouletteColor { player: PlayerId },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Action {
    Play { hand_index: usize },
    Draw,

    /// Player announces UNO (or calls out). Any time, false calls penalize caller.
    CallUno,

    ChooseColor { color: Color },
    ChooseSwapTarget { target: PlayerId },
}

pub const UNO_PENALTY: usize = 2;
pub const MERCY_LIMIT: usize = 25;

impl GameState {
    pub fn new(players: Vec<String>, mut deck: Vec<Card>) -> Result<Self> {
        if players.len() < 2 {
            bail!("need at least 2 players")
        }

        let mut state = GameState {
            players: players
                .into_iter()
                .enumerate()
                .map(|(i, name)| Player {
                    id: PlayerId(i as u8),
                    name,
                    knocked_out: false,
                    uno_called: false,
                })
                .collect(),
            hands: Vec::new(),
            draw_pile: Vec::new(),
            discard_pile: Vec::new(),
            knocked_out_pile: Vec::new(),
            top: TopCard {
                card: Card::Number {
                    color: Color::Red,
                    number: 0,
                },
                under: Vec::new(),
                current_color: None,
            },
            current_player: 0,
            direction: Direction::Clockwise,
            stacking: StackingState::default(),
            pending_choice: None,
            game_over: false,
            winner: None,
            log: Vec::new(),
        };

        // Deal 7.
        state.hands = vec![Vec::new(); state.players.len()];
        for _ in 0..7 {
            for i in 0..state.players.len() {
                let card = deck.pop().ok_or_else(|| anyhow::anyhow!("deck too small"))?;
                state.hands[i].push(card);
            }
        }

        // Flip first non-action.
        while let Some(card) = deck.pop() {
            if card.is_action() {
                state.discard_pile.push(card);
                continue;
            }

            state.top.card = card;
            state.top.current_color = state.top.card.color();
            break;
        }

        state.draw_pile = deck;
        state.log.push(format!("Start card: {}", state.top.card.short_name()));
        Ok(state)
    }

    pub fn current_player_id(&self) -> PlayerId {
        self.players[self.current_player].id
    }

    pub fn player_index(&self, id: PlayerId) -> Option<usize> {
        self.players.iter().position(|p| p.id == id)
    }

    pub fn legal_moves_for(&self, player_index: usize) -> Vec<usize> {
        let hand = &self.hands[player_index];
        hand.iter()
            .enumerate()
            .filter(|(_, c)| c.can_be_played_on(&self.top, &self.stacking))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn apply(&mut self, actor: PlayerId, action: Action) -> Result<()> {
        if self.game_over {
            bail!("game over")
        }

        let actor_index = self
            .player_index(actor)
            .ok_or_else(|| anyhow::anyhow!("unknown player"))?;
        if self.players[actor_index].knocked_out {
            bail!("player knocked out")
        }

        if let Some(choice) = &self.pending_choice {
            match (choice, action) {
                (PendingChoice::ChooseColor { player }, Action::ChooseColor { color })
                    if *player == actor =>
                {
                    self.top.current_color = Some(color);
                    self.pending_choice = None;
                    self.log.push(format!("{} chose color {color}", self.players[actor_index].name));
                    self.advance_turn(1);
                    self.post_turn_maintenance()?;
                    return Ok(());
                }
                (PendingChoice::ChooseSwapTarget { player }, Action::ChooseSwapTarget { target })
                    if *player == actor =>
                {
                    self.resolve_swap(actor, target)?;
                    self.pending_choice = None;
                    self.advance_turn(1);
                    self.post_turn_maintenance()?;
                    return Ok(());
                }
                (PendingChoice::ChooseRouletteColor { player }, Action::ChooseColor { color })
                    if *player == actor =>
                {
                    self.resolve_color_roulette(actor_index, color)?;
                    self.pending_choice = None;
                    // Roulette target loses turn after drawing.
                    self.advance_turn(1);
                    self.advance_turn(1);
                    self.post_turn_maintenance()?;
                    return Ok(());
                }
                _ => bail!("action not allowed: pending choice"),
            }
        }

        match action {
            Action::CallUno => {
                self.handle_uno_call(actor_index)?;
            }
            Action::Draw => {
                self.handle_draw(actor_index)?;
            }
            Action::Play { hand_index } => {
                self.handle_play(actor_index, hand_index)?;
            }
            Action::ChooseColor { .. } | Action::ChooseSwapTarget { .. } => {
                bail!("unexpected choice action")
            }
        }

        Ok(())
    }

    fn handle_uno_call(&mut self, caller_index: usize) -> Result<()> {
        let eligible: Vec<usize> = self
            .players
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                !p.knocked_out && self.hands[*i].len() == 1 && !p.uno_called
            })
            .map(|(i, _)| i)
            .collect();

        if eligible.is_empty() {
            self.draw_cards(caller_index, UNO_PENALTY)?;
            self.log.push(format!(
                "{} called UNO falsely and drew {UNO_PENALTY}",
                self.players[caller_index].name
            ));
            self.check_mercy_and_win()?;
            return Ok(());
        }

        for idx in eligible {
            self.draw_cards(idx, UNO_PENALTY)?;
            self.log.push(format!(
                "{} was caught without UNO and drew {UNO_PENALTY}",
                self.players[idx].name
            ));
        }

        self.check_mercy_and_win()?;
        Ok(())
    }

    fn handle_draw(&mut self, actor_index: usize) -> Result<()> {
        if actor_index != self.current_player {
            bail!("not your turn")
        }

        if self.stacking.active {
            // If stacking is active and you draw, you take the full penalty and lose your turn.
            let total = self.stacking.total as usize;
            self.draw_cards(actor_index, total)?;
            self.log.push(format!(
                "{} drew {total} (stack penalty)",
                self.players[actor_index].name
            ));
            self.stacking = StackingState::default();
            self.advance_turn(1);
            self.post_turn_maintenance()?;
            return Ok(());
        }

        // Regular draw-until-playable rule.
        loop {
            self.draw_cards(actor_index, 1)?;
            let last = *self
                .hands[actor_index]
                .last()
                .ok_or_else(|| anyhow::anyhow!("draw failed"))?;
            if last.can_be_played_on(&self.top, &self.stacking) {
                // Auto-play the drawn card.
                let idx = self.hands[actor_index].len() - 1;
                self.handle_play(actor_index, idx)?;
                break;
            }
        }

        Ok(())
    }

    fn handle_play(&mut self, actor_index: usize, hand_index: usize) -> Result<()> {
        if actor_index != self.current_player {
            bail!("not your turn")
        }

        let card = *self
            .hands[actor_index]
            .get(hand_index)
            .ok_or_else(|| anyhow::anyhow!("invalid hand index"))?;

        if !card.can_be_played_on(&self.top, &self.stacking) {
            bail!("card not playable")
        }

        // Remove from hand.
        let card = self.hands[actor_index].remove(hand_index);
        self.players[actor_index].uno_called = self.hands[actor_index].len() == 1
            && self.players[actor_index].uno_called;
        self.log.push(format!(
            "{} played {}",
            self.players[actor_index].name,
            card.short_name()
        ));

        // Reset current color unless overwritten.
        self.top.current_color = card.color().or(self.top.current_color);

        // Default: update top card.
        self.top.card = card;
        self.top.under.clear();

        // Apply effects.
        match card {
            Card::Number { number: 7, .. } => {
                // Force swap.
                self.pending_choice = Some(PendingChoice::ChooseSwapTarget {
                    player: self.players[actor_index].id,
                });
                self.log.push("7 played: must swap hands".to_string());
                return Ok(());
            }
            Card::Number { number: 0, .. } => {
                self.pass_hands();
                self.advance_turn(1);
                self.post_turn_maintenance()?;
            }
            Card::Number { .. } => {
                self.advance_turn(1);
                self.post_turn_maintenance()?;
            }
            Card::Skip { .. } => {
                self.advance_turn(2);
                self.post_turn_maintenance()?;
            }
            Card::Reverse { .. } => {
                self.direction = self.direction.flip();
                if self.active_player_count() == 2 {
                    self.advance_turn(2);
                } else {
                    self.advance_turn(1);
                }
                self.post_turn_maintenance()?;
            }
            Card::SkipEveryone { .. } => {
                self.advance_turn(1);
                self.post_turn_maintenance()?;
            }
            Card::DiscardAll { color } => {
                // Discard All matching color from player's hand.
                let mut i = 0;
                while i < self.hands[actor_index].len() {
                    if self.hands[actor_index][i].color() == Some(color) {
                        let extra = self.hands[actor_index].remove(i);
                        self.top.under.push(extra);
                    } else {
                        i += 1;
                    }
                }
                self.advance_turn(1);
                self.post_turn_maintenance()?;
            }
            Card::Draw { amount, .. } => {
                self.stack_or_apply_draw(amount);
                // Next turn proceeds; victim must respond.
                self.advance_turn(1);
                self.post_turn_maintenance()?;
            }
            Card::Wild { kind } => match kind {
                WildKind::ReverseDraw4 => {
                    self.direction = self.direction.flip();
                    if self.active_player_count() == 2 {
                        // Special rule: you draw 4.
                        self.draw_cards(actor_index, 4)?;
                        self.log.push(format!(
                            "2 players: {} drew 4 (Wild Reverse +4)",
                            self.players[actor_index].name
                        ));
                        self.pending_choice = Some(PendingChoice::ChooseColor {
                            player: self.players[actor_index].id,
                        });
                        return Ok(());
                    }

                    self.stack_or_apply_draw(4);
                    self.pending_choice = Some(PendingChoice::ChooseColor {
                        player: self.players[actor_index].id,
                    });
                    return Ok(());
                }
                WildKind::Draw6 => {
                    self.stack_or_apply_draw(6);
                    self.pending_choice = Some(PendingChoice::ChooseColor {
                        player: self.players[actor_index].id,
                    });
                    return Ok(());
                }
                WildKind::Draw10 => {
                    self.stack_or_apply_draw(10);
                    self.pending_choice = Some(PendingChoice::ChooseColor {
                        player: self.players[actor_index].id,
                    });
                    return Ok(());
                }
                WildKind::ColorRoulette => {
                    // Next player chooses a color.
                    let next = self.next_player_index(1);
                    let next_id = self.players[next].id;
                    self.pending_choice = Some(PendingChoice::ChooseRouletteColor { player: next_id });
                    self.log.push(format!(
                        "Color roulette: {} must choose color",
                        self.players[next].name
                    ));
                    // Keep current player; choice belongs to next.
                    return Ok(());
                }
            },
        }

        self.check_mercy_and_win()?;
        Ok(())
    }

    fn resolve_swap(&mut self, player: PlayerId, target: PlayerId) -> Result<()> {
        let a = self
            .player_index(player)
            .ok_or_else(|| anyhow::anyhow!("unknown player"))?;
        let b = self
            .player_index(target)
            .ok_or_else(|| anyhow::anyhow!("unknown target"))?;

        if a == b {
            bail!("cannot swap with self")
        }
        if self.players[b].knocked_out {
            bail!("cannot swap with knocked out player")
        }

        self.hands.swap(a, b);
        self.players[a].uno_called = false;
        self.players[b].uno_called = false;
        self.log.push(format!(
            "{} swapped hands with {}",
            self.players[a].name, self.players[b].name
        ));
        Ok(())
    }

    fn resolve_color_roulette(&mut self, target_index: usize, chosen: Color) -> Result<()> {
        self.log.push(format!(
            "{} chose roulette color {chosen}",
            self.players[target_index].name
        ));

        loop {
            let Some(card) = self.draw_one_anywhere()? else {
                bail!("no more cards")
            };

            let is_match = card.color() == Some(chosen) && !matches!(card, Card::Wild { .. });
            self.hands[target_index].push(card);

            if is_match {
                break;
            }
        }

        Ok(())
    }

    fn pass_hands(&mut self) {
        if self.players.len() < 2 {
            return;
        }

        match self.direction {
            Direction::Clockwise => {
                let last = self.hands.pop().unwrap();
                self.hands.insert(0, last);
            }
            Direction::CounterClockwise => {
                let first = self.hands.remove(0);
                self.hands.push(first);
            }
        }

        for p in &mut self.players {
            p.uno_called = false;
        }
        self.log.push("0 played: all hands passed".to_string());
    }

    fn stack_or_apply_draw(&mut self, amount: u8) {
        self.stacking.active = true;
        self.stacking.total += amount as u16;
        self.stacking.min = amount;
        self.log.push(format!("Stacking now at +{}", self.stacking.total));
    }

    fn active_player_count(&self) -> usize {
        self.players.iter().filter(|p| !p.knocked_out).count()
    }

    fn advance_turn(&mut self, steps: usize) {
        for _ in 0..steps {
            self.current_player = self.next_player_index(1);
        }
    }

    fn next_player_index(&self, steps: usize) -> usize {
        let mut idx = self.current_player;
        for _ in 0..steps {
            idx = match self.direction {
                Direction::Clockwise => (idx + 1) % self.players.len(),
                Direction::CounterClockwise => (idx + self.players.len() - 1) % self.players.len(),
            };

            // Skip knocked out players.
            while self.players[idx].knocked_out {
                idx = match self.direction {
                    Direction::Clockwise => (idx + 1) % self.players.len(),
                    Direction::CounterClockwise => (idx + self.players.len() - 1) % self.players.len(),
                };
            }
        }
        idx
    }

    fn post_turn_maintenance(&mut self) -> Result<()> {
        self.check_mercy_and_win()?;

        // Reset UNO protection if not at one card.
        for i in 0..self.players.len() {
            if self.hands[i].len() != 1 {
                self.players[i].uno_called = false;
            }
        }

        Ok(())
    }

    fn draw_cards(&mut self, player_index: usize, count: usize) -> Result<()> {
        for _ in 0..count {
            let Some(card) = self.draw_one_anywhere()? else {
                bail!("no cards available")
            };
            self.hands[player_index].push(card);
        }
        Ok(())
    }

    fn draw_one_anywhere(&mut self) -> Result<Option<Card>> {
        if let Some(card) = self.draw_pile.pop() {
            return Ok(Some(card));
        }

        // Reshuffle: discard pile (excluding current top) + knocked out pile.
        let mut refill = Vec::new();
        refill.append(&mut self.discard_pile);
        refill.append(&mut self.knocked_out_pile);

        if refill.is_empty() {
            return Ok(None);
        }

        // Deterministic but not random here; caller can supply pre-shuffled deck
        // in singleplayer and server will shuffle on refill.
        refill.reverse();
        self.draw_pile = refill;

        Ok(self.draw_pile.pop())
    }

    fn check_mercy_and_win(&mut self) -> Result<()> {
        // Mercy.
        for i in 0..self.players.len() {
            if self.players[i].knocked_out {
                continue;
            }

            if self.hands[i].len() >= MERCY_LIMIT {
                self.players[i].knocked_out = true;
                self.players[i].uno_called = false;
                self.knocked_out_pile.append(&mut self.hands[i]);
                self.log
                    .push(format!("{} was knocked out (Mercy)", self.players[i].name));
            }
        }

        // Win conditions.
        for i in 0..self.players.len() {
            if self.players[i].knocked_out {
                continue;
            }

            if self.hands[i].is_empty() {
                self.game_over = true;
                self.winner = Some(self.players[i].id);
                self.log.push(format!("{} wins!", self.players[i].name));
                return Ok(());
            }
        }

        let alive: Vec<_> = self
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.knocked_out)
            .collect();
        if alive.len() == 1 {
            self.game_over = true;
            self.winner = Some(alive[0].1.id);
            self.log.push(format!("{} wins by knockout!", alive[0].1.name));
        }

        Ok(())
    }
}
