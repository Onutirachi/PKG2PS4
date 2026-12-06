//! PKG2PS4: envia PKGs do PC para o PS4 e instala pela rede.

use clap::Parser;

#[derive(Parser)]
#[command(version, about)]
struct Cli {}

fn main() -> anyhow::Result<()> {
    let _cli = Cli::parse();
    println!("pkg2ps4 {}", env!("CARGO_PKG_VERSION"));
    Ok(())
}
