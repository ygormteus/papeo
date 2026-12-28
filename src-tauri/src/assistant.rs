//! Transporte exclusivo para uma instalação do Ollama no próprio computador.
//! Não inicia processos, não instala modelos e não armazena entradas ou saídas.
use futures_util::future::{AbortHandle, Abortable};
use papeo_core::assistant::{self as core, Request, Response};
use papeo_core::communication::{Origin, Scope};
use papeo_core::i18n::tr;
use reqwest::{Client, RequestBuilder};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const TAGS: &str = "http://127.0.0.1:11434/api/tags";
const SHOW: &str = "http://127.0.0.1:11434/api/show";
const GENERATE: &str = "http://127.0.0.1:11434/api/generate";

struct Flight {
    id: String,
    ticket: String,
    handle: AbortHandle,
}
#[derive(Default)]
pub struct Assistant(Mutex<Option<Flight>>);

fn invalid() -> String {
    tr("Conta inválida.").into()
}
fn unavailable() -> String {
    tr("O Ollama local não respondeu. Verifique se está aberto e atualizado neste computador.")
        .into()
}
fn unsupported() -> String {
    tr("Escolha um modelo local de texto instalado no Ollama. Modelos remotos não são aceitos.")
        .into()
}
fn failed() -> String {
    tr("O modelo local não conseguiu concluir. Revise o trecho ou escolha outro modelo.").into()
}

fn validate(app: &AppHandle, scope: &Scope, origin: &Origin) -> Result<(), String> {
    let s = crate::communication::service(app, scope)?;
    if !origin.valid(&s) {
        return Err(invalid());
    }
    let allowed = match origin {
        Origin::Mail { .. } => s.kind.is_email() && s.mail.is_some(),
        Origin::Talk { .. } => s.talk_reader(),
        Origin::Whatsapp { chat, .. } => crate::whatsapp::public_chat(app, &s.id, chat),
        Origin::Site => false,
    };
    allowed.then_some(()).ok_or_else(invalid)
}

pub fn stop_all(app: &AppHandle) {
    if let Some(active) = app.try_state::<Assistant>() {
        if let Some(f) = active.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
            f.handle.abort();
        }
    }
}

async fn bounded(req: RequestBuilder, limit: usize, fail: fn() -> String) -> Result<Value, String> {
    let mut res = req.send().await.map_err(|_| fail())?;
    if !res.status().is_success() || res.content_length().is_some_and(|n| n > limit as u64) {
        return Err(fail());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| fail())? {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(fail());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| fail())
}

async fn run(
    app: &AppHandle,
    scope: &Scope,
    origin: &Origin,
    request: Request,
) -> Result<Response, String> {
    if !request.authorized() {
        return Err(unsupported());
    }
    validate(app, scope, origin)?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| unavailable())?;
    let tags = bounded(client.get(TAGS), 1024 * 1024, unavailable).await?;
    validate(app, scope, origin)?;
    let models = core::models(&tags);
    if let Request::Generate { model, .. } = &request {
        if !models.contains(model) {
            return Err(unsupported());
        }
        let show = bounded(
            client
                .post(SHOW)
                .json(&json!({"model":model.forced_local(),"verbose":false})),
            1024 * 1024,
            unsupported,
        )
        .await?;
        if !core::can_generate(&show) {
            return Err(unsupported());
        }
        let body = request.payload().ok_or_else(unsupported)?;
        validate(app, scope, origin)?;
        let reply = bounded(
            client
                .post(GENERATE)
                .timeout(Duration::from_secs(90))
                .json(&body),
            65536,
            failed,
        )
        .await?;
        validate(app, scope, origin)?;
        core::answer(&reply).ok_or_else(failed)
    } else {
        Ok(Response::Models { models })
    }
}

pub async fn request(
    app: &AppHandle,
    scope: &Scope,
    origin: &Origin,
    ticket: String,
    request: Request,
) -> Result<Response, String> {
    if ticket.len() < 8
        || ticket.len() > 64
        || !ticket
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(invalid());
    }
    let state = app.state::<Assistant>();
    let (handle, registration) = AbortHandle::new_pair();
    {
        let mut current = state.0.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(request, Request::Cancel) {
            if let Some(f) = current
                .as_ref()
                .filter(|f| f.id == scope.id && f.ticket == ticket)
            {
                f.handle.abort();
            }
            return Ok(Response::Cancelled);
        }
        if current.is_some() {
            return Err(tr("O assistente local já está em uso. Aguarde a conclusão.").into());
        }
        *current = Some(Flight {
            id: scope.id.clone(),
            ticket: ticket.clone(),
            handle,
        });
    }
    let result = Abortable::new(run(app, scope, origin, request), registration)
        .await
        .unwrap_or(Ok(Response::Cancelled));
    let mut current = state.0.lock().unwrap_or_else(|e| e.into_inner());
    if current
        .as_ref()
        .is_some_and(|f| f.ticket == ticket && f.id == scope.id)
    {
        *current = None;
        result
    } else {
        Ok(Response::Cancelled)
    }
}
