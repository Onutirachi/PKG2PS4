//! Comunicação com o PS4: payload, BinLoader e FTP do GoldHEN.

pub mod binloader;
pub mod console;
pub mod discovery;
pub mod errors;
pub mod ftp;
#[cfg(test)]
mod ftp_fake;
pub mod installed;
pub mod payload;

/// Porta principal do nosso payload no console.
pub const PAYLOAD_PORT: u16 = 12850;
/// Portas que o payload pode usar (se a principal estiver presa por uma instância antiga).
pub const PAYLOAD_PORTS: [u16; 4] = [12850, 12851, 12852, 12853];
