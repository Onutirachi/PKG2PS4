//! Mensagens para o usuário em português e inglês (T056).
//!
//! O servidor atende páginas em idiomas diferentes ao mesmo tempo e grava mensagens em disco (estado
//! dos envios, da biblioteca), então cada mensagem leva as duas línguas e a página mostra a sua. O
//! `Display` é o português (CLI e logs).

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

/// Uma mensagem nas duas línguas. Em JSON: `{"pt": "...", "en": "..."}`; ao ler, aceita também um
/// texto simples (estado gravado antes do T056), que vale para as duas.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Text {
    pub pt: String,
    pub en: String,
}

/// Monta um [`Text`] com `format!` nas duas línguas; os argumentos valem para as duas.
///
/// ```
/// let n = 3;
/// let t = pkg2ps4_text::text!("{n} arquivos", "{n} files");
/// assert_eq!(t.en, "3 files");
/// ```
#[macro_export]
macro_rules! text {
    ($pt:literal, $en:literal $(,)?) => {
        $crate::Text::new(format!($pt), format!($en))
    };
    ($pt:literal, $en:literal, $($arg:tt)*) => {
        $crate::Text::new(format!($pt, $($arg)*), format!($en, $($arg)*))
    };
}

impl Text {
    pub fn new(pt: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            pt: pt.into(),
            en: en.into(),
        }
    }

    /// O mesmo texto nas duas línguas (número, caminho, texto que veio de fora).
    pub fn same(s: impl Into<String>) -> Self {
        let s = s.into();
        Self {
            en: s.clone(),
            pt: s,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pt.is_empty() && self.en.is_empty()
    }

    /// `self` + `sep` + `other`, em cada língua (ex.: "esperando o console: " + motivo).
    pub fn then(&self, sep: &str, other: &Text) -> Text {
        Text::new(
            format!("{}{sep}{}", self.pt, other.pt),
            format!("{}{sep}{}", self.en, other.en),
        )
    }

    /// Prefixo antes de uma mensagem: `prefix.then(": ", other)`.
    pub fn colon(&self, other: &Text) -> Text {
        self.then(": ", other)
    }

    /// Aplica a mesma transformação nas duas línguas.
    pub fn map(&self, f: impl Fn(&str) -> String) -> Text {
        Text::new(f(&self.pt), f(&self.en))
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.pt)
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Plain(String),
            Both { pt: String, en: String },
        }
        Ok(match Repr::deserialize(d)? {
            Repr::Plain(s) => Text::same(s),
            Repr::Both { pt, en } => Text { pt, en },
        })
    }
}

/// Algo que sabe se descrever nas duas línguas (os erros mostrados na interface).
pub trait Localized {
    fn text(&self) -> Text;
}

impl Localized for Text {
    fn text(&self) -> Text {
        self.clone()
    }
}

/// Erro de E/S nas duas línguas. O texto do sistema vem na língua do Windows, então os casos comuns
/// têm frase própria; os outros levam o texto do sistema nas duas.
pub fn io(e: &std::io::Error) -> Text {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NotFound => text!("não encontrado", "not found"),
        K::PermissionDenied => text!("sem permissão de acesso", "permission denied"),
        K::ConnectionRefused => text!("conexão recusada", "connection refused"),
        K::ConnectionReset => text!("conexão interrompida", "connection reset"),
        K::ConnectionAborted => text!("conexão abortada", "connection aborted"),
        K::NotConnected => text!("sem conexão", "not connected"),
        K::AddrInUse => text!("porta já em uso", "address already in use"),
        K::AddrNotAvailable => text!("endereço indisponível", "address not available"),
        K::HostUnreachable => text!("aparelho inalcançável", "host unreachable"),
        K::NetworkUnreachable => text!("rede inalcançável", "network unreachable"),
        K::BrokenPipe => text!("conexão fechada pelo outro lado", "broken pipe"),
        K::AlreadyExists => text!("já existe", "already exists"),
        K::TimedOut => text!("tempo esgotado", "timed out"),
        K::UnexpectedEof => text!("fim inesperado dos dados", "unexpected end of data"),
        K::StorageFull => text!("disco cheio", "disk full"),
        K::IsADirectory => text!("é uma pasta", "is a folder"),
        K::NotADirectory => text!("não é uma pasta", "not a folder"),
        K::ResourceBusy => text!("em uso por outro programa", "in use by another program"),
        _ => Text::same(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macro_formats_both() {
        let port = 2121;
        let t = text!("porta {port}", "port {port}");
        assert_eq!(t, Text::new("porta 2121", "port 2121"));
        let t = text!("{} de {}", "{} of {}", 1, 2);
        assert_eq!(t.en, "1 of 2");
        assert_eq!(t.to_string(), "1 de 2");
    }

    #[test]
    fn json_both_ways() {
        let t = text!("olá", "hello");
        let j = serde_json::to_string(&t).unwrap();
        assert_eq!(j, r#"{"pt":"olá","en":"hello"}"#);
        assert_eq!(serde_json::from_str::<Text>(&j).unwrap(), t);
        // estado antigo: texto simples
        assert_eq!(
            serde_json::from_str::<Text>(r#""antigo""#).unwrap(),
            Text::same("antigo")
        );
    }

    #[test]
    fn io_errors() {
        let e = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert_eq!(io(&e).en, "not found");
    }
}
