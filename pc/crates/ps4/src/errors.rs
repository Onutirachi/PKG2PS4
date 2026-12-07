//! Códigos de erro do console (BGFT / AppInstUtil) traduzidos para mensagens ao usuário.
//!
//! Fontes divergem em alguns códigos; ver `specs/20261206-1732-pkg2ps4-v1/research.md` §1.

use pkg2ps4_text::{Text, text};

/// Descrição curta do erro para mostrar ao usuário.
pub fn describe_console_error(code: u32) -> Text {
    match code {
        0x8099_0001 => text!(
            "serviço de download já iniciado",
            "download service already started"
        ),
        0x8099_0004 => text!(
            "argumento inválido (URL ou dados do PKG)",
            "invalid argument (URL or PKG data)"
        ),
        0x8099_0007 | 0x8099_0088 => text!(
            "este conteúdo já está instalado",
            "this content is already installed"
        ),
        0x8099_0015 => text!(
            "já existe uma tarefa antiga deste conteúdo no console; \
             remova em Notificações > Downloads e tente de novo",
            "an old task for this content is already on the console; \
             remove it in Notifications > Downloads and try again"
        ),
        0x8099_0019 => text!(
            "a tarefa não existe mais no console",
            "the task no longer exists on the console"
        ),
        0x8099_0039 | 0x8099_0085 | 0x80A3_0026 => text!(
            "espaço insuficiente no console",
            "not enough space on the console"
        ),
        0x8099_0086 => text!(
            "há downloads antigos na lista de notificações; remova-os e tente de novo",
            "there are old downloads in the notification list; remove them and try again"
        ),
        // o status aparece em hexadecimal legível: 0x80991404 = HTTP 404
        c if c & 0xFFFF_F000 == 0x8099_1000 => text!(
            "o console recebeu HTTP {:X} ao baixar o PKG do PC",
            "the console got HTTP {:X} while downloading the PKG from the PC",
            c & 0xFFF
        ),
        _ => text!("erro desconhecido do console", "unknown console error"),
    }
}

/// Mensagens do nosso payload (`payload/src/server.c`, em português) nas duas línguas. Texto
/// desconhecido vale para as duas.
pub fn describe_payload_message(message: &str) -> Text {
    let en = match message {
        "task_id ausente" => "missing task_id",
        "sem memória" => "out of memory",
        "campos obrigatórios: url, content_id, package_type, size" => {
            "required fields: url, content_id, package_type, size"
        }
        "o console recusou a instalação" => "the console refused the install",
        "falha ao consultar o progresso" => "failed to query the progress",
        "o console recusou a operação" => "the console refused the operation",
        "title_id ausente" => "missing title_id",
        "falha ao consultar o aplicativo" => "failed to query the app",
        "content_id inválido" => "invalid content_id",
        "ícone vazio ou grande demais" => "icon empty or too large",
        "não foi possível gravar o ícone" => "could not save the icon",
        "ícone incompleto" => "incomplete icon",
        "requisição inválida" => "invalid request",
        "erro" => "error",
        _ => message,
    };
    Text::new(message, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes() {
        assert!(
            describe_console_error(0x8099_0015)
                .pt
                .contains("tarefa antiga")
        );
        assert!(describe_console_error(0x8099_0085).en.contains("space"));
        assert_eq!(
            describe_console_error(0x8099_1404),
            Text::new(
                "o console recebeu HTTP 404 ao baixar o PKG do PC",
                "the console got HTTP 404 while downloading the PKG from the PC"
            )
        );
        assert_eq!(
            describe_console_error(0x1234).pt,
            "erro desconhecido do console"
        );
    }

    #[test]
    fn payload_messages() {
        assert_eq!(
            describe_payload_message("o console recusou a instalação").en,
            "the console refused the install"
        );
        assert_eq!(describe_payload_message("outra").en, "outra");
    }
}
