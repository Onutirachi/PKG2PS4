//! Diálogo nativo do sistema para escolher PKGs e pastas (T053).
//!
//! Só serve a quem usa a interface no próprio PC: a janela abre na tela do PC, não no aparelho que
//! fez o pedido. Um diálogo por vez. Sem ambiente gráfico (Linux sem `DISPLAY` nem
//! `WAYLAND_DISPLAY`), o botão não aparece e o cadastro por caminho continua valendo.

use pkg2ps4_text::{Localized, Text, text};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// O que escolher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind {
    /// Um ou mais `.pkg`.
    Files,
    /// Uma pasta.
    Folder,
}

/// Quem abre o diálogo. A implementação de verdade é [`native`]; os testes usam uma falsa.
pub trait Picker: Send + Sync {
    /// Dá para abrir um diálogo nesta máquina?
    fn available(&self) -> bool;
    /// Abre o diálogo e espera a escolha (bloqueia a thread). Vazio = cancelado. `english`: textos
    /// do diálogo em inglês (o idioma da página que pediu).
    fn pick(&self, kind: PickKind, english: bool) -> Vec<PathBuf>;
}

/// Diálogo do sistema (Windows: o do Explorer; Linux: o do portal do ambiente gráfico).
pub fn native() -> Arc<dyn Picker> {
    Arc::new(Native)
}

struct Native;

impl Picker for Native {
    fn available(&self) -> bool {
        if cfg!(target_os = "linux") {
            ["DISPLAY", "WAYLAND_DISPLAY"]
                .iter()
                .any(|v| std::env::var_os(v).is_some_and(|s| !s.is_empty()))
        } else {
            cfg!(windows)
        }
    }

    fn pick(&self, kind: PickKind, english: bool) -> Vec<PathBuf> {
        let say = |pt: &'static str, en: &'static str| if english { en } else { pt };
        let dialog = rfd::FileDialog::new();
        #[cfg(windows)]
        let dialog = match foreground::Window::get() {
            Some(w) => dialog.set_parent(&w),
            None => dialog,
        };
        match kind {
            PickKind::Files => dialog
                .set_title(say("PKG2PS4: adicionar arquivos", "PKG2PS4: add files"))
                .add_filter(say("Pacotes do PS4", "PS4 packages"), &["pkg"])
                .add_filter(say("Todos os arquivos", "All files"), &["*"])
                .pick_files()
                .unwrap_or_default(),
            PickKind::Folder => dialog
                .set_title(say("PKG2PS4: adicionar pasta", "PKG2PS4: add folder"))
                .pick_folder()
                .into_iter()
                .collect(),
        }
    }
}

/// Janela em primeiro plano (o navegador onde a pessoa clicou), dona do diálogo.
///
/// O Windows não deixa um processo em segundo plano pôr uma janela na frente: sem dona, o diálogo abria
/// atrás do navegador. Com o navegador como dona, ele abre por cima dele (e o deixa inativo enquanto
/// estiver aberto, como o diálogo do próprio navegador).
#[cfg(windows)]
mod foreground {
    use std::num::NonZeroIsize;

    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
        Win32WindowHandle, WindowHandle,
    };

    pub struct Window(NonZeroIsize);

    impl Window {
        #[allow(unsafe_code)]
        pub fn get() -> Option<Self> {
            // SAFETY: GetForegroundWindow não tem pré-condições; devolve nulo se não houver janela.
            let hwnd =
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            NonZeroIsize::new(hwnd as isize).map(Self)
        }
    }

    impl HasWindowHandle for Window {
        #[allow(unsafe_code)]
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
            // SAFETY: o rfd só usa o identificador como dona do diálogo enquanto ele está aberto; se a
            // janela fechar antes, o Windows trata o identificador inválido como "sem dona".
            Ok(unsafe { WindowHandle::borrow_raw(raw) })
        }
    }

    impl HasDisplayHandle for Window {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Ok(DisplayHandle::windows())
        }
    }
}

/// Por que o diálogo não abriu.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DialogError {
    Remote,
    Unavailable,
    Busy,
}

impl Localized for DialogError {
    fn text(&self) -> Text {
        match self {
            Self::Remote => text!(
                "o diálogo só abre para quem usa a interface no próprio PC; digite o caminho",
                "the dialog only opens for whoever uses the page on the PC itself; type the path"
            ),
            Self::Unavailable => text!(
                "não há como abrir um diálogo neste PC; digite o caminho",
                "a dialog cannot be opened on this PC; type the path"
            ),
            Self::Busy => text!(
                "já há um diálogo aberto no PC",
                "a dialog is already open on the PC"
            ),
        }
    }
}

impl std::fmt::Display for DialogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text().pt)
    }
}

/// Garante um diálogo por vez.
pub struct Dialog {
    picker: Arc<dyn Picker>,
    open: Arc<AtomicBool>,
}

/// Solta a vez quando a thread do diálogo termina.
struct OpenGuard(Arc<AtomicBool>);

impl Drop for OpenGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Dialog {
    pub fn new(picker: Arc<dyn Picker>) -> Self {
        Self {
            picker,
            open: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn available(&self) -> bool {
        self.picker.available()
    }

    /// Abre o diálogo numa thread à parte e devolve o escolhido (vazio = cancelado).
    pub async fn pick(
        &self,
        kind: PickKind,
        remote: bool,
        english: bool,
    ) -> Result<Vec<PathBuf>, DialogError> {
        if remote {
            return Err(DialogError::Remote);
        }
        if !self.picker.available() {
            return Err(DialogError::Unavailable);
        }
        if self.open.swap(true, Ordering::AcqRel) {
            return Err(DialogError::Busy);
        }
        // A thread do diálogo é quem libera a vez: se a página desistir do pedido (fechou, recarregou),
        // a janela continua aberta no PC e um segundo diálogo não deve abrir por cima.
        let picker = self.picker.clone();
        let open = OpenGuard(self.open.clone());
        let r = tokio::task::spawn_blocking(move || {
            let _open = open;
            picker.pick(kind, english)
        })
        .await;
        Ok(r.unwrap_or_default())
    }
}
