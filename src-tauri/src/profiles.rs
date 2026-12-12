//! Perfis nomeados no Windows. A adesão se aplica só à criação. O perfil
//! de uma conta existente nunca muda por causa da variável de ambiente.
use papeo_core::i18n::tr;
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};
use tauri::Webview;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_13;
use windows::core::{Interface, PWSTR};

// A webview provisória já tem um rótulo no Tauri. Uma segunda abertura
// não pode adotá-la nem alterar a seleção antes da confirmação do perfil.
// O mutex protege só o conjunto, nunca uma chamada à UI ou ao WebView2.
static OPENING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);

pub struct Opening(String);

pub fn reserve(service: Option<&papeo_core::Service>) -> Result<Option<Opening>, String> {
    let Some(service) = service.filter(|s| s.webview_profile) else {
        return Ok(None);
    };
    let mut opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if !opening.insert(service.id.clone()) {
        return Err(tr("Esta conta já está sendo aberta. Tente novamente em instantes.").into());
    }
    Ok(Some(Opening(service.id.clone())))
}

impl Drop for Opening {
    fn drop(&mut self) {
        OPENING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

fn supports_profiles(version: &str) -> bool {
    // Exigir uma versão posterior à introdução de CreateControllerWithOptions.
    version
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .is_some_and(|major| major >= 102)
}

#[cfg(feature = "selftest")]
thread_local! {
    // Apenas na thread que pede a criação sintética.
    pub static FAILURE: std::cell::Cell<Option<TestFailure>>=const {std::cell::Cell::new(None)};
}
#[cfg(feature = "selftest")]
#[derive(Clone, Copy)]
pub enum TestFailure {
    Runtime,
    Name,
}

pub fn supported() -> bool {
    #[cfg(feature = "selftest")]
    if matches!(FAILURE.get(), Some(TestFailure::Runtime)) {
        return false;
    }
    tauri::webview_version().is_ok_and(|s| supports_profiles(&s))
}

pub fn for_new_account() -> bool {
    std::env::var_os("PAPEO_EXPERIMENTAL_PROFILES").as_deref() == Some(std::ffi::OsStr::new("1"))
        && supported()
}

pub fn unavailable() -> String {
    tr("Não foi possível confirmar o perfil isolado da conta. Atualize o WebView2.").to_owned()
}

/// A consulta real do nome é obrigatória. Uma versão que ignore a opção de
/// perfil jamais pode receber o endereço da conta no perfil padrão.
pub fn verify(view: &Webview, expected: &str) -> Result<(), String> {
    #[cfg(feature = "selftest")]
    let expected = if matches!(FAILURE.get(), Some(TestFailure::Name)) {
        // Repete o clique exatamente quando a página provisória já existe.
        // O cenário confere a recuperação da seleção e a ausência de navegação.
        use tauri::Manager as _;
        let _ = crate::webviews::activate(view.app_handle(), Some(view.label().to_owned()));
        "invalid"
    } else {
        expected
    };
    let (tx, rx) = std::sync::mpsc::channel();
    view.with_webview(move |platform| {
        let mut name = PWSTR::null();
        // SAFETY: o controlador vive na thread COM. O retorno de ProfileName
        // pertence ao chamador e é liberado por take_pwstr.
        let profile = unsafe {
            platform
                .controller()
                .CoreWebView2()
                .and_then(|core| core.cast::<ICoreWebView2_13>())
                .and_then(|v| v.Profile())
                .and_then(|p| p.ProfileName(&mut name))
        };
        let _ = tx.send(profile.ok().map(|()| webview2_com::take_pwstr(name)));
    })
    .map_err(|_| unavailable())?;
    if rx
        .recv_timeout(std::time::Duration::from_secs(3))
        .ok()
        .flatten()
        .is_some_and(|name| name.eq_ignore_ascii_case(expected))
    {
        Ok(())
    } else {
        Err(unavailable())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reject_unknown_or_legacy_runtime() {
        for version in ["", "Dev", "100.0.1234.0", "101.0.0.0"] {
            assert!(!super::supports_profiles(version));
        }
        assert!(super::supports_profiles("102.0.1245.1"));
    }
}
