# uno-cli

UNO Show 'Em No Mercy as a Rust terminal app.

## Run

- Singleplayer vs bots:
  - `cargo run -- single --bots 3`

- Host a LAN lobby:
  - `cargo run -- host --bind 0.0.0.0:4242 --name Host --max-players 6 --bots 2`
  - In the host TUI, press `s` to start the game.

- Join a LAN lobby:
  - `cargo run -- join 192.168.1.10:4242 --name Alice`

## Controls

- `←/→` or `h/l`: select card
- `Enter`: play selected card
- `d`: draw (or take stack penalty)
- `u`: call/call-out UNO (any time; false calls draw 2)
- `r/g/b/y`: choose wild/roulette color
- `1-6`: choose swap target
- `?`: help overlay
- `q`/`Esc`: quit

## Deck

By default, uses the No Mercy deck list you provided. You can override it with `--deck path/to/deck.toml` (disabled by default unless you pass the flag).
