//! Comunicação com o PS4: payload, BinLoader e FTP do GoldHEN.

pub mod binloader;
pub mod payload;

/// Porta em que o nosso payload escuta no console.
pub const PAYLOAD_PORT: u16 = 12850;
