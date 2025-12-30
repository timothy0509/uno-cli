use crate::game::{Card, Color, WildKind};
use anyhow::{bail, Context, Result};
use rand::seq::SliceRandom;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeckConfig {
    pub colored: ColoredPerColor,
    pub wilds: WildCounts,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColoredPerColor {
    /// Count for each number card 0..=9
    pub numbers: u8,

    pub skip: u8,
    pub skip_all: u8,
    pub reverse: u8,
    pub draw_two: u8,
    pub draw_four: u8,
    pub discard_all: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WildCounts {
    pub reverse_draw_four: u8,
    pub draw_six: u8,
    pub draw_ten: u8,
    pub color_roulette: u8,
}

impl DeckConfig {
    pub fn no_mercy_default() -> Self {
        // User-confirmed deck list.
        // Each of 4 colors: 2x each number 0-9, 3 skip, 2 skip all, 3 reverse,
        // 3 draw two, 2 draw four, 3 discard all.
        // Wilds: 8 reverse draw four, 4 draw six, 4 draw ten, 8 color roulette.
        Self {
            colored: ColoredPerColor {
                numbers: 2,
                skip: 3,
                skip_all: 2,
                reverse: 3,
                draw_two: 3,
                draw_four: 2,
                discard_all: 3,
            },
            wilds: WildCounts {
                reverse_draw_four: 8,
                draw_six: 4,
                draw_ten: 4,
                color_roulette: 8,
            },
        }
    }

    pub fn describe(&self) -> String {
        let mut lines = Vec::new();
        lines.push("Deck configuration:".to_string());
        lines.push(format!("- Per color: numbers x{} (0-9)", self.colored.numbers));
        lines.push(format!("- Per color: Skip x{}", self.colored.skip));
        lines.push(format!("- Per color: Skip Everyone x{}", self.colored.skip_all));
        lines.push(format!("- Per color: Reverse x{}", self.colored.reverse));
        lines.push(format!("- Per color: Draw Two x{}", self.colored.draw_two));
        lines.push(format!("- Per color: Draw Four x{}", self.colored.draw_four));
        lines.push(format!("- Per color: Discard All x{}", self.colored.discard_all));
        lines.push("- Wilds:".to_string());
        lines.push(format!(
            "  - Wild Reverse Draw 4 x{}",
            self.wilds.reverse_draw_four
        ));
        lines.push(format!("  - Wild Draw 6 x{}", self.wilds.draw_six));
        lines.push(format!("  - Wild Draw 10 x{}", self.wilds.draw_ten));
        lines.push(format!(
            "  - Wild Color Roulette x{}",
            self.wilds.color_roulette
        ));

        let total_cards = self.total_cards();
        lines.push(format!("- Total cards: {total_cards}"));
        lines.join("\n")
    }

    pub fn total_cards(&self) -> usize {
        let colored_per_color = (10 * self.colored.numbers as usize)
            + self.colored.skip as usize
            + self.colored.skip_all as usize
            + self.colored.reverse as usize
            + self.colored.draw_two as usize
            + self.colored.draw_four as usize
            + self.colored.discard_all as usize;

        (colored_per_color * 4)
            + self.wilds.reverse_draw_four as usize
            + self.wilds.draw_six as usize
            + self.wilds.draw_ten as usize
            + self.wilds.color_roulette as usize
    }

    pub fn build_shuffled_deck(&self, rng: &mut ChaCha8Rng) -> Result<Vec<Card>> {
        let mut cards = Vec::with_capacity(self.total_cards());

        for &color in &[Color::Red, Color::Yellow, Color::Green, Color::Blue] {
            for n in 0u8..=9u8 {
                for _ in 0..self.colored.numbers {
                    cards.push(Card::Number { color, number: n });
                }
            }

            for _ in 0..self.colored.skip {
                cards.push(Card::Skip { color });
            }

            for _ in 0..self.colored.skip_all {
                cards.push(Card::SkipEveryone { color });
            }

            for _ in 0..self.colored.reverse {
                cards.push(Card::Reverse { color });
            }

            for _ in 0..self.colored.draw_two {
                cards.push(Card::Draw { color, amount: 2 });
            }

            for _ in 0..self.colored.draw_four {
                cards.push(Card::Draw { color, amount: 4 });
            }

            for _ in 0..self.colored.discard_all {
                cards.push(Card::DiscardAll { color });
            }
        }

        for _ in 0..self.wilds.reverse_draw_four {
            cards.push(Card::Wild {
                kind: WildKind::ReverseDraw4,
            });
        }
        for _ in 0..self.wilds.draw_six {
            cards.push(Card::Wild {
                kind: WildKind::Draw6,
            });
        }
        for _ in 0..self.wilds.draw_ten {
            cards.push(Card::Wild {
                kind: WildKind::Draw10,
            });
        }
        for _ in 0..self.wilds.color_roulette {
            cards.push(Card::Wild {
                kind: WildKind::ColorRoulette,
            });
        }

        cards.shuffle(rng);
        Ok(cards)
    }
}

pub fn load_optional_deck(path: Option<&Path>) -> Result<DeckConfig> {
    let Some(path) = path else {
        return Ok(DeckConfig::no_mercy_default());
    };

    let content = std::fs::read_to_string(path)
        .with_context(|| format!("read deck config {}", path.display()))?;
    let cfg: DeckConfig = toml::from_str(&content)
        .with_context(|| format!("parse deck config {}", path.display()))?;

    validate_deck_config(&cfg)?;
    Ok(cfg)
}

fn validate_deck_config(cfg: &DeckConfig) -> Result<()> {
    // Very lightweight sanity checks, more can be added later.
    if cfg.colored.numbers == 0 {
        bail!("deck.colored.numbers must be > 0")
    }

    // Optional: ensure total doesn't go to zero.
    let total = cfg.total_cards();
    if total < 20 {
        bail!("deck config seems too small: total {total}")
    }

    // show user a stable breakdown for debugging
    let mut map = BTreeMap::<&'static str, usize>::new();
    map.insert("total", total);

    Ok(())
}
