//! Chamadas pelo leitor (spec 53): aviso da que toca, recusar, linhas na
//! conversa e a chamada de voz em curso (uma por vez no app).
//!
//! O som vai e volta pela janela principal (`UI_WEBVIEW`), que pede ao
//! sistema o microfone com cancelamento de eco: o microfone chega em blocos
//! de 960 amostras (16 kHz, mono, `i16`) pelo `wa_call_mic` (corpo cru), e o
//! som da outra pessoa vai pelo canal passado ao atender ou ligar.
//!
//! Locks: a vaga da chamada (`CallSlot`) tem `Mutex` próprio, pego sozinho
//! (nunca com o registro, um guarda ou o estado).

use super::*;
use papeo_whatsapp::{
    CallAudio, CallLine, CallOffer, CallOutcome, CallState, CALL_FRAME, RING_SECS,
};
use tauri::ipc::{Channel, InvokeResponseBody};

/// Chamadas mudaram (`{ id }`): a tela pede `wa_calls`.
pub const CALL_EVENT: &str = "papeo://wa-call";
/// Atender ou ligar sem resposta da biblioteca nesse prazo desiste.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// Blocos do microfone num pedido (o resto é atraso).
const MIC_FRAMES_MAX: usize = 8;
/// Código provisório de uma chamada feita, até a biblioteca dar o real.
const PENDING: &str = "start:";
/// Depois do prazo, quanto ainda esperar a biblioteca entregar a chamada
/// (para encerrá-la em vez de deixá-la pendurada).
const START_GRACE: Duration = Duration::from_secs(5);
/// Número de cada par de canais de som (o canal velho não mexe na chamada
/// nova).
static AUDIO_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A chamada em curso no app.
#[derive(Default)]
pub struct CallSlot(Mutex<Option<Live>>);

struct Live {
    /// Conta.
    id: String,
    call: String,
    chat: String,
    from_me: bool,
    mic: async_channel::Sender<Vec<i16>>,
    /// Número dos canais de som desta chamada (`plumb`).
    audio: u64,
    /// Quando começou (segundos Unix) e quando ganhou som.
    started: i64,
    talked: Option<Instant>,
    muted: bool,
    state: CallState,
}

fn slot(w: &Whatsapps) -> std::sync::MutexGuard<'_, Option<Live>> {
    w.call.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// Chamada tocando, para a faixa (R2).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RingView {
    /// Conta.
    pub id: String,
    pub account: String,
    pub call: String,
    pub chat: String,
    /// Nome (ou número); nenhum em conversa trancada com "Trancadas"
    /// fechada (R7).
    pub name: Option<String>,
    pub locked: bool,
    pub video: bool,
    pub group: bool,
    /// Dá para atender pelo leitor (voz, individual).
    pub answerable: bool,
    pub ts: i64,
}

/// A chamada em curso, para a barra.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveView {
    pub id: String,
    pub call: String,
    pub chat: String,
    pub name: Option<String>,
    pub from_me: bool,
    pub muted: bool,
    pub state: CallState,
    /// Segundos com som até agora.
    pub talked_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CallsView {
    pub ringing: Vec<RingView>,
    pub live: Option<LiveView>,
}

/// Nome da conversa, ou nada se trancada e escondida.
fn shown_name(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    chat: &str,
) -> (Option<String>, bool) {
    let (name, locked) = {
        let s = lock_store(store);
        let name = s
            .chat(chat)
            .and_then(|v| v.name.or(v.phone))
            .or_else(|| s.name_of(chat))
            .or_else(|| papeo_whatsapp::store::phone_of(chat));
        (name, s.is_locked(chat))
    };
    if locked && !locked_open(app, id) {
        (None, true)
    } else {
        (name, false)
    }
}

fn emit_calls(app: &AppHandle, id: &str) {
    let _ = app.emit_to(UI_WEBVIEW, CALL_EVENT, serde_json::json!({ "id": id }));
}

// ---------------------------------------------------------------------------
// Eventos da sessão

/// Chamada recebida (R1, R2).
pub(super) fn on_ring(app: &AppHandle, id: &str, store: &Mutex<Store>, offer: CallOffer) {
    // A da fila vira perdida pelo aviso de perdida, sem tocar.
    if offer.offline {
        return;
    }
    let key = {
        let mut s = lock_store(store);
        if let Some(lid) = &offer.lid {
            s.learn(lid, &offer.chat);
        }
        s.canonical(&offer.chat, offer.lid.as_deref())
    };
    emit_calls(app, id);
    // A faixa some sozinha no prazo (R3).
    let (app2, id2) = (app.clone(), id.to_owned());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(RING_SECS + 1)).await;
        emit_calls(&app2, &id2);
    });
    notify_call(app, id, store, &key, &offer, false);
}

/// Aviso do sistema de uma chamada tocando ou perdida (R1, R7).
fn notify_call(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    chat: &str,
    offer: &CallOffer,
    missed: bool,
) {
    // O site aberto por cima avisa sozinho.
    let site_open = app.state::<AppState>().lock().site_view.contains(id);
    if site_open || lock_store(store).is_muted(chat, now()) {
        return;
    }
    let (name, hidden) = shown_name(app, id, store, chat);
    let open = format!("{OPEN_PREFIX}{chat}");
    if hidden {
        let body = if missed {
            tr("Chamada perdida numa conversa trancada")
        } else {
            tr("Chamada numa conversa trancada")
        };
        let _ = crate::notify::deliver(app, id, "WhatsApp", body, Some(&open), false);
        return;
    }
    let name = name.unwrap_or_else(|| "WhatsApp".to_owned());
    let body = match (missed, offer.video, offer.group) {
        (true, false, _) => tr("Chamada de voz perdida"),
        (true, true, _) => tr("Chamada de vídeo perdida"),
        (false, false, false) => tr("Chamada de voz do WhatsApp"),
        (false, true, false) => tr("Chamada de vídeo do WhatsApp"),
        (false, false, true) => tr("Chamada de voz em grupo do WhatsApp"),
        (false, true, true) => tr("Chamada de vídeo em grupo do WhatsApp"),
    };
    let title = if missed {
        name
    } else {
        trf("{nome} está ligando", &[("nome", &name)])
    };
    let _ = crate::notify::deliver(app, id, &title, body, Some(&open), false);
}

/// Chamada recebida que parou de tocar sem ser atendida aqui (R3, R6).
pub(super) fn on_gone(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    offer: CallOffer,
    outcome: CallOutcome,
) {
    let line = CallLine {
        video: offer.video,
        group: offer.group,
        outcome,
        secs: None,
    };
    let key = lock_store(store).canonical(&offer.chat, offer.lid.as_deref());
    // Perdida com a conversa aberta e à vista já foi vista.
    let count = outcome == CallOutcome::Missed && !in_view(app, id, store, &key);
    let change = lock_store(store).add_call(&key, &offer.id, false, offer.ts, line, count);
    emit_calls(app, id);
    if change.is_some() {
        show_line(app, id, store, &key, &offer.id);
        // Nunca tocou aqui (estava desconectado): avisa a perdida.
        if offer.offline && outcome == CallOutcome::Missed && now() - offer.ts <= NOTIFY_MAX_AGE {
            notify_call(app, id, store, &key, &offer, true);
        }
    }
}

/// A conversa está aberta, destrancada e à vista na janela em foco (como
/// em `on_message`). Locks um de cada vez; `is_focused` fora deles.
fn in_view(app: &AppHandle, id: &str, store: &Mutex<Store>, chat: &str) -> bool {
    let Some(w) = registry(app) else {
        return false;
    };
    let open = lock_accounts(&w).get(id).and_then(|a| a.open_chat.clone());
    if open.as_deref() != Some(chat) {
        return false;
    }
    let locked = lock_store(store).is_locked(chat);
    if locked && !locked_open(app, id) {
        return false;
    }
    let focused = app
        .get_window(MAIN_WINDOW)
        .and_then(|win| win.is_focused().ok())
        .unwrap_or(false);
    let state = app.state::<AppState>();
    let inner = state.lock();
    focused && !inner.locked && inner.on_screen(id) && inner.reader(id)
}

/// A linha nova na conversa, para a tela e o contador.
fn show_line(app: &AppHandle, id: &str, store: &Mutex<Store>, chat: &str, call: &str) {
    let locked = app.state::<AppState>().lock().locked;
    let msg = lock_store(store).find_call(chat, call);
    if let (false, Some(msg)) = (locked, msg) {
        emit_message(app, id, store, chat, &msg.for_ui());
    }
    emit_chats(app, id);
    set_live(app, id, None, Some(unread_now(store)));
}

/// Situação da chamada em curso; no fim, a linha na conversa.
pub(super) fn on_state(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    call: &str,
    state: CallState,
) {
    let Some(w) = registry(app) else {
        return;
    };
    let ended = {
        let mut live = slot(&w);
        let Some(l) = live
            .as_mut()
            // O código provisório só vira o real com a chamada viva: um fim
            // atrasado de outra não fecha a que está começando.
            .filter(|l| {
                l.id == id
                    && (l.call == call
                        || (l.call.starts_with(PENDING)
                            && !matches!(state, CallState::Ended { .. })))
            })
        else {
            return;
        };
        call.clone_into(&mut l.call);
        if state == CallState::Active && l.talked.is_none() {
            l.talked = Some(Instant::now());
        }
        if !matches!(state, CallState::Trouble { .. }) {
            l.state = state.clone();
        }
        if matches!(state, CallState::Ended { .. }) {
            live.take()
        } else {
            None
        }
    };
    let _ = app.emit_to(
        UI_WEBVIEW,
        CALL_EVENT,
        serde_json::json!({ "id": id, "call": call, "state": state }),
    );
    let Some(l) = ended else {
        return;
    };
    let outcome = match (l.talked.is_some(), l.from_me) {
        (true, _) => CallOutcome::Talked,
        (false, true) => CallOutcome::Unanswered,
        (false, false) => CallOutcome::Missed,
    };
    let line = CallLine {
        video: false,
        group: false,
        outcome,
        secs: l
            .talked
            .map(|t| t.elapsed().as_secs().min(u64::from(u32::MAX)) as u32),
    };
    let change = lock_store(store).add_call(&l.chat, &l.call, l.from_me, l.started, line, false);
    if change.is_some() {
        show_line(app, id, store, &l.chat, &l.call);
    }
}

/// A sessão da conta parou: a chamada dela acaba sem esperar a biblioteca
/// (os eventos da geração velha não chegam mais).
pub(super) fn drop_call_of(app: &AppHandle, w: &Whatsapps, id: &str) {
    let gone = {
        let mut live = slot(w);
        if live.as_ref().is_some_and(|l| l.id == id) {
            live.take()
        } else {
            None
        }
    };
    if gone.is_some() {
        emit_calls(app, id);
    }
}

// ---------------------------------------------------------------------------
// Comandos

/// Chamadas tocando em todas as contas do leitor e a em curso.
pub fn calls(app: &AppHandle) -> CallsView {
    let Some(w) = registry(app) else {
        return CallsView::default();
    };
    let (locked, names) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let names: HashMap<String, String> = inner
            .config
            .services
            .iter()
            .map(|s| (s.id.clone(), s.name.clone()))
            .collect();
        (inner.locked, names)
    };
    let accounts: Vec<(String, Arc<Session>, Arc<Mutex<Store>>)> = lock_accounts(&w)
        .iter()
        .filter_map(|(id, a)| Some((id.clone(), a.session.clone()?, a.store.clone())))
        .collect();
    let live = slot(&w).as_ref().map(|l| {
        (
            l.id.clone(),
            l.call.clone(),
            l.chat.clone(),
            l.from_me,
            l.muted,
            l.state.clone(),
            l.talked.map(|t| t.elapsed().as_secs()),
        )
    });
    let mut out = CallsView::default();
    if let Some((id, call, chat, from_me, muted, state, talked_secs)) = live {
        // Bloqueado: só o bastante para desligar.
        // Bloqueado ou conversa trancada escondida: sem nome nem conversa.
        let (name, hidden) = match (locked, accounts.iter().find(|a| a.0 == id)) {
            (false, Some((_, _, store))) => shown_name(app, &id, store, &chat),
            _ => (None, true),
        };
        out.live = Some(LiveView {
            chat: if hidden { String::new() } else { chat },
            id,
            call,
            name,
            from_me,
            muted,
            state,
            talked_secs,
        });
    }
    if locked {
        return out;
    }
    for (id, session, store) in accounts {
        for offer in session.calls_ringing() {
            let key = lock_store(&store).canonical(&offer.chat, offer.lid.as_deref());
            let (name, hidden) = shown_name(app, &id, &store, &key);
            out.ringing.push(RingView {
                account: names.get(&id).cloned().unwrap_or_default(),
                id: id.clone(),
                answerable: offer.answerable(),
                call: offer.id,
                chat: if hidden { String::new() } else { key },
                name,
                locked: hidden,
                video: offer.video,
                group: offer.group,
                ts: offer.ts,
            });
        }
    }
    newest_first(&mut out.ringing);
    out
}

/// Da mais nova para a mais antiga. No mesmo segundo, a que chegou depois
/// vem antes (cada conta lista da mais antiga para a mais nova): a tela
/// mostra a mais antiga, e uma nova não toma o lugar dela.
fn newest_first(ringing: &mut [RingView]) {
    ringing.reverse();
    ringing.sort_by_key(|r| std::cmp::Reverse(r.ts));
}

/// Só a janela principal leva o som da chamada.
fn ensure_main(webview: &tauri::Webview) -> Result<(), String> {
    if webview.label() == UI_WEBVIEW {
        Ok(())
    } else {
        Err(tr("Atenda e ligue pela janela principal do Papeo.").into())
    }
}

/// Os canais do som: o microfone vem da janela; o som da outra pessoa vai
/// para ela em bytes (`i16` little-endian). Se a janela some, a chamada
/// acaba.
fn plumb(app: &AppHandle, speaker: Channel) -> (CallAudio, async_channel::Sender<Vec<i16>>, u64) {
    let (mic_tx, mic_rx) = async_channel::bounded::<Vec<i16>>(4);
    let (spk_tx, spk_rx) = async_channel::bounded::<Vec<i16>>(16);
    let token = AUDIO_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Ok(frame) = spk_rx.recv().await {
            let bytes: Vec<u8> = frame.iter().flat_map(|s| s.to_le_bytes()).collect();
            if speaker.send(InvokeResponseBody::Raw(bytes)).is_err() {
                // Só a chamada destes canais acaba.
                let mine = registry(&app)
                    .is_some_and(|w| slot(&w).as_ref().is_some_and(|l| l.audio == token));
                if mine {
                    let _ = call_end(&app).await;
                }
                break;
            }
        }
    });
    (
        CallAudio {
            mic: mic_rx,
            speaker: spk_tx,
        },
        mic_tx,
        token,
    )
}

/// Espera a biblioteca montar a chamada. No prazo, pede o fim (a sessão
/// encerra a chamada que ainda vier) e dá mais um tempo para ela chegar;
/// `Err` = desistiu.
async fn within_start<T>(
    session: &Session,
    start: impl std::future::Future<Output = Result<T, String>>,
) -> Result<Result<T, String>, ()> {
    tokio::pin!(start);
    tokio::select! {
        r = &mut start => return Ok(r),
        () = tokio::time::sleep(START_TIMEOUT) => {}
    }
    session.call_end().await;
    let _ = tokio::time::timeout(START_GRACE, &mut start).await;
    Err(())
}

/// Reserva a vaga (uma chamada por vez no app).
fn claim(app: &AppHandle, live: Live) -> Result<(), String> {
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let mut slot = slot(&w);
    if slot.is_some() {
        return Err(tr("Já há uma chamada em andamento.").into());
    }
    *slot = Some(live);
    Ok(())
}

/// Solta a vaga, se ainda é desta chamada.
fn release(app: &AppHandle, id: &str, call: &str) {
    if let Some(w) = registry(app) {
        let mut live = slot(&w);
        if live.as_ref().is_some_and(|l| l.id == id && l.call == call) {
            *live = None;
        }
    }
}

fn start_error(e: &str) -> String {
    match e {
        "gone" => tr("A chamada já parou de tocar.").into(),
        "notVoice" => tr("Atenda chamada de vídeo ou em grupo pelo site ou pelo celular.").into(),
        "busy" => tr("Já há uma chamada em andamento.").into(),
        "badChat" => tr("Só dá para ligar para uma pessoa.").into(),
        other => trf("O WhatsApp recusou: {erro}", &[("erro", &other)]),
    }
}

fn view_of(app: &AppHandle, call: &str) -> Result<LiveView, String> {
    calls(app)
        .live
        .filter(|l| l.call == call)
        .ok_or_else(|| tr("A chamada terminou.").into())
}

/// Atende com voz uma chamada individual que está tocando (etapa 2).
pub async fn call_accept(
    app: &AppHandle,
    webview: &tauri::Webview,
    id: &str,
    call: &str,
    speaker: Channel,
) -> Result<LiveView, String> {
    ensure_main(webview)?;
    ensure_reader(app, id)?;
    let session = session_of(app, id)?;
    let offer = session
        .calls_ringing()
        .into_iter()
        .find(|o| o.id == call)
        .ok_or_else(|| start_error("gone"))?;
    if !offer.answerable() {
        return Err(start_error("notVoice"));
    }
    let store = store_of(app, id)?;
    let chat = lock_store(&store).canonical(&offer.chat, offer.lid.as_deref());
    let (audio, mic, token) = plumb(app, speaker);
    claim(
        app,
        Live {
            id: id.to_owned(),
            call: call.to_owned(),
            chat,
            from_me: false,
            mic,
            audio: token,
            started: now(),
            talked: None,
            muted: false,
            state: CallState::Connecting,
        },
    )?;
    emit_calls(app, id);
    let result = within_start(&session, session.call_accept(call, audio)).await;
    match result {
        Ok(Ok(_)) => view_of(app, call),
        Ok(Err(e)) => {
            release(app, id, call);
            emit_calls(app, id);
            Err(start_error(&e))
        }
        Err(_) => {
            release(app, id, call);
            emit_calls(app, id);
            Err(tr("O WhatsApp não confirmou a tempo.").into())
        }
    }
}

/// Liga com voz para uma conversa individual (etapa 2).
pub async fn call_start(
    app: &AppHandle,
    webview: &tauri::Webview,
    id: &str,
    chat: &str,
    speaker: Channel,
) -> Result<LiveView, String> {
    ensure_main(webview)?;
    ensure_reader(app, id)?;
    if chat.ends_with("@g.us") || !chat.contains('@') {
        return Err(start_error("badChat"));
    }
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let session = session_of(app, id)?;
    let (audio, mic, token) = plumb(app, speaker);
    // Sem o endereço da conversa: o código aparece em `wa_calls`.
    let pending = format!("{PENDING}{token}");
    claim(
        app,
        Live {
            id: id.to_owned(),
            call: pending.clone(),
            chat: chat.to_owned(),
            from_me: true,
            mic,
            audio: token,
            started: now(),
            talked: None,
            muted: false,
            state: CallState::Calling,
        },
    )?;
    emit_calls(app, id);
    let result = within_start(&session, session.call_start(chat, audio)).await;
    match result {
        Ok(Ok(call)) => {
            if let Some(w) = registry(app) {
                if let Some(l) = slot(&w)
                    .as_mut()
                    .filter(|l| l.id == id && l.call == pending)
                {
                    l.call.clone_from(&call);
                }
            }
            emit_calls(app, id);
            view_of(app, &call)
        }
        Ok(Err(e)) => {
            release(app, id, &pending);
            emit_calls(app, id);
            Err(start_error(&e))
        }
        Err(_) => {
            release(app, id, &pending);
            emit_calls(app, id);
            Err(tr("O WhatsApp não confirmou a tempo.").into())
        }
    }
}

/// Recusa uma chamada que está tocando (R5).
pub async fn call_reject(app: &AppHandle, id: &str, call: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let session = session_of(app, id)?;
    let store = store_of(app, id)?;
    let offer = tokio::time::timeout(LIGHT_TIMEOUT, session.call_reject(call))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| start_error(&e))?;
    on_gone(app, id, &store, offer, CallOutcome::Rejected);
    Ok(())
}

/// Desliga a chamada em curso (também com o app bloqueado).
pub async fn call_end(app: &AppHandle) -> Result<(), String> {
    let Some(w) = registry(app) else {
        return Ok(());
    };
    let Some(id) = slot(&w).as_ref().map(|l| l.id.clone()) else {
        return Ok(());
    };
    let session = lock_accounts(&w).get(&id).and_then(|a| a.session.clone());
    let ended = match session {
        Some(s) => tokio::time::timeout(LIGHT_TIMEOUT, s.call_end())
            .await
            .unwrap_or(false),
        None => false,
    };
    // A biblioteca não tinha a chamada (ou não respondeu): solta a vaga.
    if !ended {
        drop_call_of(app, &w, &id);
    }
    Ok(())
}

/// Microfone da chamada em curso ligado ou mudo.
pub async fn call_mute(app: &AppHandle, muted: bool) -> Result<(), String> {
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let id = slot(&w)
        .as_ref()
        .map(|l| l.id.clone())
        .ok_or(tr("A chamada terminou."))?;
    let session = session_of(app, &id)?;
    tokio::time::timeout(LIGHT_TIMEOUT, session.call_mute(muted))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    if let Some(l) = slot(&w).as_mut().filter(|l| l.id == id) {
        l.muted = muted;
    }
    emit_calls(app, &id);
    Ok(())
}

/// Blocos do microfone (`i16` little-endian, 960 amostras cada) para a
/// chamada em curso; sem chamada, nada.
pub fn call_mic(app: &AppHandle, webview: &tauri::Webview, body: &[u8]) -> Result<(), String> {
    ensure_main(webview)?;
    let frame_bytes = CALL_FRAME * 2;
    if body.is_empty()
        || !body.len().is_multiple_of(frame_bytes)
        || body.len() / frame_bytes > MIC_FRAMES_MAX
    {
        return Err(tr("Áudio inválido.").into());
    }
    let Some(w) = registry(app) else {
        return Ok(());
    };
    let Some(mic) = slot(&w).as_ref().map(|l| l.mic.clone()) else {
        return Ok(());
    };
    for chunk in body.chunks_exact(frame_bytes) {
        let frame: Vec<i16> = chunk
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect();
        // Fila cheia: sai o bloco mais velho (atraso nunca cresce).
        let _ = mic.force_send(frame);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ringing_is_newest_first_even_in_the_same_second() {
        let ring = |call: &str, ts: i64| RingView {
            id: "svc-a".into(),
            account: String::new(),
            call: call.into(),
            chat: String::new(),
            name: None,
            locked: false,
            video: false,
            group: false,
            answerable: true,
            ts,
        };
        // Como a sessão lista: da mais antiga para a mais nova.
        let mut list = vec![ring("A", 100), ring("B", 100), ring("C", 101)];
        newest_first(&mut list);
        let order: Vec<&str> = list.iter().map(|r| r.call.as_str()).collect();
        assert_eq!(order, ["C", "B", "A"]);
    }

    #[test]
    fn errors_from_the_session_are_readable() {
        assert_eq!(start_error("gone"), tr("A chamada já parou de tocar."));
        assert_eq!(start_error("busy"), tr("Já há uma chamada em andamento."));
        assert!(start_error("rede caiu").contains("rede caiu"));
    }
}
