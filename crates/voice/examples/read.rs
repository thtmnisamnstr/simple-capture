//! Prints the sounds of every line it is given: `echo "Hello." | cargo run --example read -- gb`.

use std::io::BufRead;

use sc_voice::{Accent, Speller};

fn main() {
    let accent = match std::env::args().nth(1).as_deref() {
        Some("gb") => Accent::British,
        _ => Accent::American,
    };
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let said = Speller::of(accent).read(&line, &[]);
        let sounds: Vec<_> = said.iter().map(|s| s.sounds.as_str()).collect();
        println!("{line}\n    {}", sounds.join(" "));
    }
}
