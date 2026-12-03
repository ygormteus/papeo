//! Regras do envio agendado de e-mail (spec 41), sem disco nem rede: hora
//! aceita, limite por conta e o que fazer com um agendado vencido. O relógio
//! vem de quem chama (segundos Unix, UTC), para os testes.

use serde::{Deserialize, Serialize};

/// Menos que isto à frente: recusado no editor (R2).
pub const MIN_AHEAD: u64 = 60;
/// Mais que isto à frente: recusado (R2).
pub const MAX_AHEAD: u64 = 365 * 24 * 60 * 60;
/// Agendados por conta (R5).
pub const LIMIT: usize = 20;
/// Atraso até onde ainda envia sozinho (R7); acima disso pergunta (R8).
pub const LATE_TOLERANCE: u64 = 30 * 60;
/// Atraso que conta como "saiu com atraso" e avisa (o laço roda a cada 15 s).
pub const LATE_NOTICE: u64 = 2 * 60;

/// Por que a hora foi recusada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadTime {
    TooSoon,
    TooFar,
}

/// Confere a hora pedida (R2).
pub fn check_time(at: u64, now: u64) -> Result<(), BadTime> {
    if at < now.saturating_add(MIN_AHEAD) {
        Err(BadTime::TooSoon)
    } else if at > now.saturating_add(MAX_AHEAD) {
        Err(BadTime::TooFar)
    } else {
        Ok(())
    }
}

/// Situação de um agendado, como a lista mostra.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Esperando a hora.
    #[default]
    Waiting,
    /// No SMTP agora.
    Sending,
    /// Venceu há mais de 30 min sem sair: espera a pessoa (R8).
    Late,
    /// O app fechou no meio do envio: pode ter saído (R10).
    MaybeSent,
    /// O envio falhou; não tenta de novo sozinho (R11).
    Failed,
    /// A conta de envio mudou depois de agendar (R12).
    AccountChanged,
}

/// O que fazer agora com um agendado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Ainda não é a hora (ou espera a pessoa).
    Wait,
    /// Enviar; `late`: saiu com atraso perceptível (avisa, R7).
    Send { late: bool },
    /// Venceu há mais de 30 min: marca "Atrasado" e avisa (R8).
    MarkLate,
}

/// Decide pelo atraso desde a hora marcada, valha a causa (app fechado,
/// repouso, sem rede: R7–R9). Só `Waiting` anda sozinho.
pub fn due(state: State, at: u64, now: u64) -> Due {
    if state != State::Waiting || now < at {
        return Due::Wait;
    }
    let late = now - at;
    if late > LATE_TOLERANCE {
        Due::MarkLate
    } else {
        Due::Send {
            late: late > LATE_NOTICE,
        }
    }
}

/// Situação ao ler o arquivo ao abrir o app: a marca de envio que sobrou
/// vira "pode ter sido enviado" (nunca reenviado sozinho, R10).
pub fn on_load(state: State, sending: bool) -> State {
    if sending || state == State::Sending {
        State::MaybeSent
    } else {
        state
    }
}

/// O erro do SMTP deixa dúvida se a mensagem saiu: sem resposta do servidor
/// (tempo esgotado, conexão caída, resposta ilegível) e sem ser um erro do
/// próprio cliente antes de falar com ele. Com resposta 4xx/5xx ou erro do
/// cliente, não saiu.
pub fn smtp_unsure(answered: bool, client: bool) -> bool {
    !answered && !client
}

/// Situação depois de uma falha no envio: com dúvida, "pode ter sido
/// enviado" (nunca reenviado sem confirmar, R11); sem dúvida, "Falhou".
pub fn after_failure(unsure: bool) -> State {
    if unsure {
        State::MaybeSent
    } else {
        State::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_due_rules() {
        let now = 1_800_000_000;
        // R2: entre 1 min e 365 dias à frente.
        assert_eq!(check_time(now + 30, now), Err(BadTime::TooSoon));
        assert_eq!(check_time(now - 10, now), Err(BadTime::TooSoon));
        assert_eq!(check_time(now + 60, now), Ok(()));
        assert_eq!(check_time(now + MAX_AHEAD, now), Ok(()));
        assert_eq!(check_time(now + MAX_AHEAD + 1, now), Err(BadTime::TooFar));
        // R6: na hora, com o laço de 15 s.
        let at = now;
        assert_eq!(due(State::Waiting, at, now - 1), Due::Wait);
        assert_eq!(due(State::Waiting, at, now + 14), Due::Send { late: false });
        // R7: até 30 min, envia e avisa do atraso.
        assert_eq!(
            due(State::Waiting, at, now + 20 * 60),
            Due::Send { late: true }
        );
        assert_eq!(
            due(State::Waiting, at, now + LATE_TOLERANCE),
            Due::Send { late: true }
        );
        // R8/R9: mais de 30 min (app fechado, repouso ou sem rede): pergunta.
        assert_eq!(
            due(State::Waiting, at, now + LATE_TOLERANCE + 1),
            Due::MarkLate
        );
        // Só "esperando" anda sozinho (R10–R12).
        for s in [
            State::Late,
            State::MaybeSent,
            State::Failed,
            State::AccountChanged,
            State::Sending,
        ] {
            assert_eq!(due(s, at, now + 10), Due::Wait, "{s:?}");
        }
        // R10: marca de envio que sobrou ao abrir.
        assert_eq!(on_load(State::Waiting, true), State::MaybeSent);
        assert_eq!(on_load(State::Sending, false), State::MaybeSent);
        assert_eq!(on_load(State::Failed, false), State::Failed);
    }

    /// M5 da revisão: erro de E/S ou tempo esgotado no SMTP (pode ter sido
    /// depois do DATA) vira "pode ter sido enviado", não "Falhou".
    #[test]
    fn ambiguous_smtp_error_is_maybe_sent() {
        // Tempo esgotado, conexão caída: sem resposta, não é do cliente.
        assert!(smtp_unsure(false, false));
        // 4xx/5xx do servidor ou erro do cliente: não saiu.
        assert!(!smtp_unsure(true, false));
        assert!(!smtp_unsure(false, true));
        assert_eq!(after_failure(true), State::MaybeSent);
        assert_eq!(after_failure(false), State::Failed);
        // "Pode ter sido enviado" não anda sozinho.
        assert_eq!(due(after_failure(true), 0, 10), Due::Wait);
    }
}
