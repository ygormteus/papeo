//! Atualização automática (spec 10, R8–R15): quando o Papeo pode instalar
//! uma versão nova sem ninguém clicar. Só a decisão; quem mede os fatos e
//! instala é o app (`updater.rs`).

/// Espera entre o Papeo ver uma versão disponível e instalá-la sozinho: dá
/// tempo de uma versão com defeito ser trocada antes de chegar a todo mundo.
pub const AUTO_AFTER_SECS: u64 = 24 * 60 * 60;
/// Tempo sem teclado nem mouse para o computador contar como parado.
pub const AUTO_IDLE_SECS: u64 = 5 * 60;
/// Depois de uma instalação sozinha que falhou, quanto esperar para tentar
/// de novo (o aviso de versão nova continua à vista).
pub const AUTO_RETRY_SECS: u64 = 6 * 60 * 60;
/// Depois de uma tentativa adiada (a pessoa voltou, a rede caiu), quanto
/// esperar para tentar de novo: sem isso, o download recomeçaria a cada
/// tique.
pub const AUTO_PAUSE_SECS: u64 = 15 * 60;
/// Quedas de rede seguidas que ainda contam só como "fica para depois";
/// passando disso, vira falha com aviso (R14).
pub const AUTO_NET_TRIES: u8 = 4;

/// O que o app mediu na hora de decidir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AutoFacts {
    /// "Atualizar sozinho" ligado (e a verificação também).
    pub enabled: bool,
    /// Quando este Papeo viu a versão disponível pela primeira vez
    /// (segundos Unix); sem a hora guardada, só o aviso.
    pub seen: Option<u64>,
    /// Agora (segundos Unix).
    pub now: u64,
    /// Tempo sem uso do computador; `None` se o sistema não informa.
    pub idle_secs: Option<u64>,
    /// Tela apagada: só decide onde o sistema não informa o tempo parado.
    pub display_asleep: bool,
    /// Outro programa em tela cheia ou em modo de apresentação (filme,
    /// slides): ninguém mexe no teclado, mas há gente olhando para a tela.
    pub presenting: bool,
    /// Planilha, PDF ou documento com mudanças, gravação que ainda não
    /// chegou ao Nextcloud ou editor de e-mail aberto em janela.
    pub unsaved: bool,
    /// Chamada tocando ou em curso (leitor do WhatsApp), ou microfone,
    /// câmera ou som em uso num site há pouco.
    pub in_call: bool,
    /// Download em andamento.
    pub downloading: bool,
    /// E-mail na espera do "desfazer" ou sendo enviado.
    pub sending: bool,
    /// Há algo escrito ou anexado ainda não enviado, na interface do Papeo
    /// ou num campo de texto de um site.
    pub held: bool,
    /// Última instalação sozinha que falhou (segundos Unix).
    pub failed_at: Option<u64>,
    /// Última tentativa adiada (segundos Unix).
    pub tried_at: Option<u64>,
}

/// O computador está parado: sem teclado nem mouse há [`AUTO_IDLE_SECS`].
/// A tela apagada só vale onde o sistema não informa esse tempo (ela
/// sozinha não basta: quem acabou de travar a tela pode voltar em seguida).
pub fn quiet(idle_secs: Option<u64>, display_asleep: bool) -> bool {
    match idle_secs {
        Some(secs) => secs >= AUTO_IDLE_SECS,
        None => display_asleep,
    }
}

/// A versão já pode ser instalada sozinha pela idade (sem contar o momento).
pub fn auto_due(seen: Option<u64>, now: u64) -> bool {
    seen.is_some_and(|at| now.saturating_sub(at) >= AUTO_AFTER_SECS)
}

/// Pode instalar agora, sem ninguém clicar?
pub fn auto_ready(f: &AutoFacts) -> bool {
    let waited = |at: Option<u64>, secs: u64| at.is_none_or(|at| f.now.saturating_sub(at) >= secs);
    f.enabled
        && auto_due(f.seen, f.now)
        && quiet(f.idle_secs, f.display_asleep)
        && !f.presenting
        && waited(f.failed_at, AUTO_RETRY_SECS)
        && waited(f.tried_at, AUTO_PAUSE_SECS)
        && !f.unsaved
        && !f.in_call
        && !f.downloading
        && !f.sending
        && !f.held
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60;

    fn ready() -> AutoFacts {
        AutoFacts {
            enabled: true,
            seen: Some(1_000),
            now: 1_000 + DAY,
            idle_secs: Some(AUTO_IDLE_SECS),
            ..AutoFacts::default()
        }
    }

    #[test]
    fn installs_only_when_everything_is_quiet() {
        assert!(auto_ready(&ready()));
        // Cada impedimento sozinho segura a instalação.
        for blocked in [
            AutoFacts {
                enabled: false,
                ..ready()
            },
            AutoFacts {
                unsaved: true,
                ..ready()
            },
            AutoFacts {
                in_call: true,
                ..ready()
            },
            AutoFacts {
                downloading: true,
                ..ready()
            },
            AutoFacts {
                sending: true,
                ..ready()
            },
            AutoFacts {
                held: true,
                ..ready()
            },
            AutoFacts {
                presenting: true,
                ..ready()
            },
        ] {
            assert!(!auto_ready(&blocked), "{blocked:?}");
        }
    }

    #[test]
    fn waits_a_day_after_seeing_the_release() {
        assert!(!auto_due(Some(1_000), 1_000 + DAY - 1));
        assert!(auto_due(Some(1_000), 1_000 + DAY));
        // Sem a hora em que a versão foi vista, nunca sozinho.
        assert!(!auto_due(None, u64::MAX));
        // Relógio que voltou (hora no futuro) não conta como vencido.
        assert!(!auto_due(Some(5_000), 1_000));
        assert!(!auto_ready(&AutoFacts {
            now: 1_000 + DAY - 1,
            ..ready()
        }));
    }

    #[test]
    fn needs_an_idle_computer_or_a_dark_screen() {
        assert!(!auto_ready(&AutoFacts {
            idle_secs: Some(AUTO_IDLE_SECS - 1),
            ..ready()
        }));
        // Sistema que não informa o tempo parado: só com a tela apagada.
        assert!(!auto_ready(&AutoFacts {
            idle_secs: None,
            ..ready()
        }));
        assert!(auto_ready(&AutoFacts {
            idle_secs: None,
            display_asleep: true,
            ..ready()
        }));
        // Tela apagada há pouco (a pessoa travou a tela e pode voltar): o
        // tempo parado continua valendo.
        assert!(!auto_ready(&AutoFacts {
            idle_secs: Some(10),
            display_asleep: true,
            ..ready()
        }));
    }

    #[test]
    fn a_failure_waits_before_trying_again() {
        let now = ready().now;
        assert!(!auto_ready(&AutoFacts {
            failed_at: Some(now - AUTO_RETRY_SECS + 1),
            ..ready()
        }));
        assert!(auto_ready(&AutoFacts {
            failed_at: Some(now - AUTO_RETRY_SECS),
            ..ready()
        }));
        // Tentativa adiada: pausa curta, para o download não recomeçar a
        // cada tique.
        assert!(!auto_ready(&AutoFacts {
            tried_at: Some(now - AUTO_PAUSE_SECS + 1),
            ..ready()
        }));
        assert!(auto_ready(&AutoFacts {
            tried_at: Some(now - AUTO_PAUSE_SECS),
            ..ready()
        }));
    }
}
