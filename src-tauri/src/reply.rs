//! Resposta rápida (mini janela da barra e notificações): escreve e envia uma
//! mensagem numa conversa do WhatsApp/Telegram sem trazer o app para frente.
//! No Nextcloud Talk conectado ao leitor (spec 43), o envio vai pela API do
//! Talk, sem página: `send_talk`.
//!
//! O envio é feito pelo próprio site, no script injetado
//! (`__papeoReply`/`__papeoReplyStatus` em `notification_shim.js`), que só
//! envia depois de conferir o nome da conversa no cabeçalho. O Papeo acompanha
//! o resultado lendo a página (`eval_with_callback`): os sites continuam sem
//! nenhum comando novo.

use crate::state::{now_secs, publish, AppState, ChatMessage, Inner, Snapshot};
use papeo_core::i18n::{tr, trf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Webview};

/// Limite de texto de uma resposta rápida.
pub const MAX_REPLY_CHARS: usize = 4096;
/// Espera o site carregar (conta que estava dormindo).
const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Prazo da página para abrir a conversa e enviar, contado desde que o
/// pedido entra na fila dela; depois disso ela não escreve nem envia.
const PAGE_DEADLINE_MS: u64 = 30_000;
/// Espera do Papeo: maior que o prazo da página, para ler o resultado final.
const SEND_TIMEOUT: Duration = Duration::from_secs(40);
const POLL: Duration = Duration::from_millis(400);

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn clean_chat(chat: &str) -> String {
    let chat: String = chat.chars().filter(|c| !c.is_control()).collect();
    papeo_core::clip(chat.trim(), 100)
}

/// Normaliza o texto: quebras de linha `\n`, sem outros caracteres de
/// controle, sem espaços nas pontas.
fn clean_text(text: &str) -> Result<String, String> {
    let text: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return Err(tr("Escreva a mensagem.").into());
    }
    if text.chars().count() > MAX_REPLY_CHARS {
        return Err(trf(
            "Mensagem longa demais (máximo {max} caracteres).",
            &[("max", &MAX_REPLY_CHARS)],
        ));
    }
    Ok(text.to_owned())
}

fn failure(code: &str) -> String {
    match code {
        "chat" => tr("Não encontrei essa conversa. Abra a conversa para responder."),
        "ambiguous" => tr("Há mais de uma conversa com esse nome. Abra a conversa para responder."),
        "draft" => tr("Há um rascunho nessa conversa. Abra a conversa para terminar."),
        "unsupported" => tr("Esse serviço não aceita resposta rápida."),
        // Spec 14: o site mudou e o Papeo não acha mais o campo ou a busca.
        "probes" => tr("O site dessa conta mudou e a resposta rápida está indisponível. Abra a conversa para responder."),
        "timeout" => tr("O site demorou e a mensagem não foi enviada. Tente de novo."),
        "send" => tr("O site não aceitou a mensagem; ela não foi enviada."),
        // Não dá para saber se saiu: reenviar poderia duplicar.
        "unsure" => tr("Não consegui confirmar o envio. Confira a conversa antes de mandar de novo."),
        // Talk pela API (spec 43, R8): senha de app recusada ou ausente.
        "talk_auth" => tr("Reconecte o Talk para responder."),
        "talk_down" => tr("Sem conexão com o Nextcloud; a mensagem não foi enviada."),
        // WhatsApp no leitor (spec 52, R15): sem conexão nativa ou sem vínculo.
        "wa_down" => tr("Sem conexão com o WhatsApp; a mensagem não foi enviada."),
        // Slack/Teams (spec 43, R12): o campo achado é de um fio (thread).
        "thread" => tr("Esse campo é de um fio, não da conversa."),
        _ => tr("A mensagem não foi enviada. Abra a conversa para conferir."),
    }
    .to_owned()
}

/// Lê o andamento do envio na página.
fn status(webview: &Webview, id: u64) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    webview
        .eval_with_callback(
            format!("window.__papeoReplyStatus ? window.__papeoReplyStatus({id}) : 'unknown'"),
            move |result| {
                let _ = tx.send(result);
            },
        )
        .ok()?;
    let raw = rx.recv_timeout(Duration::from_secs(5)).ok()?;
    serde_json::from_str::<String>(&raw).ok()
}

/// Desiste: pede à página para não escrever nem enviar e lê o resultado
/// final. Se ainda não há resultado, o envio é incerto.
fn give_up(webview: &Webview, id: u64, started: bool) -> String {
    let _ = webview.eval(format!(
        "window.__papeoReplyCancel && window.__papeoReplyCancel({id})"
    ));
    std::thread::sleep(Duration::from_millis(1500));
    match status(webview, id).as_deref() {
        Some("pending") => "unsure".to_owned(),
        // A página recarregou: se o pedido já estava andando, pode ter saído.
        Some("unknown") if started => "unsure".to_owned(),
        Some("unknown") => "error".to_owned(),
        Some(other) => other.to_owned(),
        None => "unsure".to_owned(),
    }
}

/// Carrega a conta escondida, se estiver dormindo, e espera o site ficar pronto.
fn ensure_loaded(app: &AppHandle, id: &str) -> Result<Webview, String> {
    let state = app.state::<AppState>();
    let (service, area) = {
        let mut inner = state.lock();
        let service = inner.service(id)?.clone();
        // Conta como uso: a hibernação automática espera.
        inner.last_used.insert(id.to_owned(), Instant::now());
        (service, inner.area)
    };
    if app.get_webview(id).is_none() {
        // Sem o lock: add_child espera a thread principal.
        crate::webviews::create_service_webview(app, &service, area)?;
        crate::webviews::apply_layout(app);
    }
    let start = Instant::now();
    loop {
        let ready = state
            .lock()
            .health
            .get(id)
            .is_some_and(|h| h.last_beat.is_some());
        if ready {
            break;
        }
        if start.elapsed() > LOAD_TIMEOUT {
            return Err(tr("A conta ainda está carregando. Tente de novo em instantes.").into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    app.get_webview(id)
        .ok_or_else(|| tr("A conta foi fechada.").to_owned())
}

/// Envia `text` para a conversa `chat` da conta `id`. Bloqueia até o site
/// (ou o servidor do Talk) confirmar: rode fora da thread principal.
/// `open`: a conversa exata das recentes (`talk:<token>`), quando há.
pub fn send(
    app: &AppHandle,
    id: &str,
    chat: &str,
    text: &str,
    open: Option<&str>,
) -> Result<Snapshot, String> {
    let chat = clean_chat(chat);
    if chat.is_empty() {
        return Err(tr("Conversa inválida.").into());
    }
    let text = clean_text(text)?;
    let (by_api, wa) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let service = inner.service(id)?;
        (service.kind.replies_by_api(), service.wa_reader())
    };
    if wa {
        return send_wa(app, id, &chat, &text, open);
    }
    if by_api {
        return send_talk(app, id, &chat, &text, open);
    }
    {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.locked {
            return Err(tr("Desbloqueie o Papeo primeiro.").into());
        }
        if !inner.service(id)?.kind.supports_chat() {
            return Err(failure("unsupported"));
        }
        if !inner.can_reply(id) {
            return Err(failure("probes"));
        }
    }
    let webview = ensure_loaded(app, id)?;
    // Só no próprio site do serviço (outra página aberta nele não recebe o
    // texto), e só se o app não foi bloqueado enquanto a conta carregava.
    let page = webview.url().map(|u| u.to_string()).unwrap_or_default();
    {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.locked {
            return Err(tr("Desbloqueie o Papeo primeiro.").into());
        }
        if !papeo_core::same_site(&inner.service(id)?.url, &page) {
            return Err(failure("chat"));
        }
    }

    let reply_id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let chat_js = serde_json::to_string(&chat).map_err(|e| e.to_string())?;
    let text_js = serde_json::to_string(&text).map_err(|e| e.to_string())?;
    webview
        .eval(format!(
            "window.__papeoReply && window.__papeoReply({reply_id}, {chat_js}, {text_js}, {PAGE_DEADLINE_MS})"
        ))
        .map_err(|e| e.to_string())?;

    let start = Instant::now();
    let mut unknown = 0;
    let mut started = false;
    let result = loop {
        std::thread::sleep(POLL);
        if start.elapsed() > SEND_TIMEOUT {
            break give_up(&webview, reply_id, started);
        }
        match status(&webview, reply_id).as_deref() {
            Some("pending") => started = true,
            // A página recarregou ou ainda não registrou o pedido.
            Some("unknown") | None => {
                unknown += 1;
                if unknown >= 8 {
                    break give_up(&webview, reply_id, started);
                }
            }
            Some(other) => break other.to_owned(),
        }
    };
    if result != "ok" {
        return Err(failure(&result));
    }

    {
        let state = app.state::<AppState>();
        state.lock().push_recent(
            id,
            &chat,
            ChatMessage {
                body: papeo_core::clip(&text, 240),
                at: now_secs(),
                mine: true,
            },
        );
    }
    Ok(publish(app))
}

/// Qual conversa do WhatsApp no leitor responder (spec 52, R15): a chave
/// (`wa:<jid>`) pedida ou, pelo nome, a única recente com ele; sempre das
/// recentes que o próprio leitor preencheu.
fn wa_key(inner: &Inner, id: &str, chat: &str, open: Option<&str>) -> Result<String, String> {
    let prefix = crate::whatsapp::OPEN_PREFIX;
    let wanted = open
        .filter(|o| o.starts_with(prefix))
        .or_else(|| chat.starts_with(prefix).then_some(chat));
    let key = match wanted {
        Some(key) => key.to_owned(),
        None => match inner.recent_key(id, chat).filter(|k| k.starts_with(prefix)) {
            Some(key) => key,
            None => {
                let same = inner
                    .recent
                    .iter()
                    .filter(|c| c.service_id == id && c.title == chat)
                    .count();
                return Err(failure(if same > 1 { "ambiguous" } else { "chat" }));
            }
        },
    };
    if !inner.has_recent_key(id, &key) {
        return Err(failure("chat"));
    }
    Ok(key)
}

/// Resposta rápida pelo WhatsApp no leitor: sem página, pela conexão
/// nativa; o lock só para ler a conta e a conversa, nunca durante a rede.
fn send_wa(
    app: &AppHandle,
    id: &str,
    chat: &str,
    text: &str,
    open: Option<&str>,
) -> Result<Snapshot, String> {
    let (key, title) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.locked {
            return Err(tr("Desbloqueie o Papeo primeiro.").into());
        }
        if !inner.can_reply(id) {
            return Err(failure("wa_down"));
        }
        let key = wa_key(&inner, id, chat, open)?;
        let title = inner
            .recent_title(id, &key)
            .unwrap_or_else(|| chat.to_owned());
        (key, title)
    };
    let jid = key
        .strip_prefix(crate::whatsapp::OPEN_PREFIX)
        .unwrap_or_default()
        .to_owned();
    let sent = tauri::async_runtime::block_on(crate::whatsapp::quick_reply(app, id, &jid, text));
    if let Err(fail) = sent {
        return Err(failure(match fail {
            crate::whatsapp::QuickFail::Down => "wa_down",
            crate::whatsapp::QuickFail::Refused => "chat",
            crate::whatsapp::QuickFail::Unsure => "unsure",
        }));
    }
    app.state::<AppState>().lock().push_recent_keyed(
        id,
        &title,
        Some(&key),
        ChatMessage {
            body: papeo_core::clip(text, 240),
            at: now_secs(),
            mine: true,
        },
    );
    Ok(publish(app))
}

/// Qual sala do Talk responder: a chave (`talk:<token>`) pedida ou, pelo
/// nome, a única recente com ele. O token vem sempre das recentes (que o
/// vigia do Talk preencheu), nunca de um site.
fn talk_key(inner: &Inner, id: &str, chat: &str, open: Option<&str>) -> Result<String, String> {
    let wanted = open
        .filter(|o| o.starts_with(crate::talk::OPEN_PREFIX))
        .or_else(|| chat.starts_with(crate::talk::OPEN_PREFIX).then_some(chat));
    let key = match wanted {
        Some(key) => key.to_owned(),
        None => match inner.recent_key(id, chat) {
            Some(key) => key,
            None => {
                let same = inner
                    .recent
                    .iter()
                    .filter(|c| c.service_id == id && c.title == chat)
                    .count();
                return Err(failure(if same > 1 { "ambiguous" } else { "chat" }));
            }
        },
    };
    if !inner.has_recent_key(id, &key) {
        return Err(failure("chat"));
    }
    Ok(key)
}

/// Resposta rápida pelo Talk (spec 43, R6–R9): sem página e sem acordar a
/// conta; o lock só para ler a conta e a sala, nunca durante a rede.
fn send_talk(
    app: &AppHandle,
    id: &str,
    chat: &str,
    text: &str,
    open: Option<&str>,
) -> Result<Snapshot, String> {
    let (key, title) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.locked {
            return Err(tr("Desbloqueie o Papeo primeiro.").into());
        }
        if !inner.can_reply(id) {
            return Err(failure("talk_auth"));
        }
        let key = talk_key(&inner, id, chat, open)?;
        let title = inner
            .recent_title(id, &key)
            .unwrap_or_else(|| chat.to_owned());
        (key, title)
    };
    let token = key
        .strip_prefix(crate::talk::OPEN_PREFIX)
        .unwrap_or_default()
        .to_owned();
    let sent = tauri::async_runtime::block_on(crate::talk::quick_reply(app, id, &token, text));
    if let Err(fail) = sent {
        return Err(failure(match fail {
            crate::talk::QuickFail::Auth => "talk_auth",
            crate::talk::QuickFail::Down => "talk_down",
            crate::talk::QuickFail::Refused => "send",
            crate::talk::QuickFail::Unsure => "unsure",
        }));
    }
    // Respondida: entra como "minha" e a sala fica vista (R4).
    app.state::<AppState>().lock().push_recent_keyed(
        id,
        &title,
        Some(&key),
        ChatMessage {
            body: papeo_core::clip(text, 240),
            at: now_secs(),
            mine: true,
        },
    );
    Ok(publish(app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed_and_limited() {
        assert_eq!(
            clean_text("  oi\r\ntudo\u{7} bem ").unwrap(),
            "oi\ntudo bem"
        );
        assert!(clean_text(" \n ").is_err());
        assert!(clean_text(&"a".repeat(MAX_REPLY_CHARS + 1)).is_err());
        assert_eq!(clean_chat(" Ana\u{0} "), "Ana");
    }

    #[test]
    fn talk_room_comes_from_the_recents() {
        use papeo_core::{Config, Service, ServiceKind};
        let service =
            Service::new(ServiceKind::Nextcloud, None, Some("cloud.x.com".into())).unwrap();
        let id = service.id.clone();
        let mut inner = Inner::new(Config {
            services: vec![service],
            ..Config::default()
        });
        let msg = |body: &str| ChatMessage {
            body: body.into(),
            at: now_secs(),
            mine: false,
        };
        // Spec 43, R3: duas salas "Equipe" ficam separadas pelo token.
        inner.push_recent_keyed(&id, "Equipe", Some("talk:aaaa1111"), msg("oi"));
        inner.push_recent_keyed(&id, "Equipe", Some("talk:bbbb2222"), msg("olá"));
        inner.push_recent_keyed(&id, "Bia", Some("talk:cccc3333"), msg("e aí"));
        assert_eq!(inner.recent.len(), 3);
        // Pelo token pedido.
        assert_eq!(
            talk_key(&inner, &id, "Equipe", Some("talk:bbbb2222")).unwrap(),
            "talk:bbbb2222"
        );
        // O aviso traz o token no lugar do nome.
        assert_eq!(
            talk_key(&inner, &id, "talk:aaaa1111", None).unwrap(),
            "talk:aaaa1111"
        );
        // Pelo nome, só quando é único.
        assert_eq!(talk_key(&inner, &id, "Bia", None).unwrap(), "talk:cccc3333");
        assert_eq!(
            talk_key(&inner, &id, "Equipe", None).unwrap_err(),
            failure("ambiguous")
        );
        // Token fora das recentes (inventado por alguém): recusado.
        assert_eq!(
            talk_key(&inner, &id, "X", Some("talk:zzzz9999")).unwrap_err(),
            failure("chat")
        );
        // Outra conta não usa as salas desta.
        assert!(talk_key(&inner, "svc-outra", "Bia", None).is_err());
    }
}
