//! Códigos de erro do console (BGFT / AppInstUtil) traduzidos para mensagens em português.
//!
//! Fontes divergem em alguns códigos; ver `specs/20261206-1732-pkg2ps4-v1/research.md` §1.

/// Descrição curta do erro para mostrar ao usuário.
pub fn describe_console_error(code: u32) -> String {
    let text = match code {
        0x8099_0001 => "serviço de download já iniciado",
        0x8099_0004 => "argumento inválido (URL ou dados do PKG)",
        0x8099_0007 | 0x8099_0088 => "este conteúdo já está instalado",
        0x8099_0015 => {
            "já existe uma tarefa antiga deste conteúdo no console; \
             remova em Notificações > Downloads e tente de novo"
        }
        0x8099_0019 => "a tarefa não existe mais no console",
        0x8099_0039 | 0x8099_0085 | 0x80A3_0026 => "espaço insuficiente no console",
        0x8099_0086 => "há downloads antigos na lista de notificações; remova-os e tente de novo",
        c if c & 0xFFFF_F000 == 0x8099_1000 => {
            // o status aparece em hexadecimal legível: 0x80991404 = HTTP 404
            return format!(
                "o console recebeu HTTP {:X} ao baixar o PKG do PC",
                c & 0xFFF
            );
        }
        _ => "erro desconhecido do console",
    };
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes() {
        assert!(describe_console_error(0x8099_0015).contains("tarefa antiga"));
        assert!(describe_console_error(0x8099_0085).contains("espaço"));
        assert_eq!(
            describe_console_error(0x8099_1404),
            "o console recebeu HTTP 404 ao baixar o PKG do PC"
        );
        assert_eq!(
            describe_console_error(0x1234),
            "erro desconhecido do console"
        );
    }
}
