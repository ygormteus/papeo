//! Autoteste no app de verdade (só com `--features selftest`; o app
//! publicado não tem este código). Roda com dados temporários, sobe um
//! servidor local com uma "conta" de teste e confere, nas webviews reais
//! (WebKit no Mac, WebView2 no Windows):
//! - os jeitos de os sites abrirem links (link comum, o do WhatsApp que
//!   cancela o clique e clica num link invisível, janela em branco,
//!   `window.open` direto) chegam ao Papeo uma vez só;
//! - links do próprio mensageiro ficam com ele;
//! - conversas sem contador na lista do site (lidas lá ou no celular)
//!   saem das não lidas, e o site consegue falar com o Papeo mesmo numa
//!   porta fora da padrão;
//! - a prévia abre com o link e fecha com ⌘W/Ctrl+W vindo da página;
//! - um anexo (PDF) baixado com "Visualizar antes" abre na janela de anexo
//!   (Quick Look no Mac, página no Windows) sem ir para os downloads; salvar
//!   copia para lá e fechar apaga o temporário.
//! - "Abrir com" (spec 35 R28): arquivo pedido pelo sistema abre numa
//!   janela de planilha, uma vez só, e com o app bloqueado espera o
//!   desbloqueio.
//! - editor de planilhas (spec 35): a janela edita e salva o `.xlsx` pelos
//!   comandos da capability `sheets`, o `.csv` só grava depois da
//!   confirmação e o bloqueio esconde a janela.
//! - documentos de texto (spec 50): "Abrir com" de um `.docx` abre a janela
//!   de documento, que lê o modelo, guarda uma edição e salva pelos
//!   comandos da capability `writer`; o bloqueio esconde a janela.
//!
//! Uso: `pnpm build && cargo run -p papeo --features selftest` (a feature
//! liga `tauri/custom-protocol`: as janelas locais usam o `dist`, nunca o
//! `pnpm dev`). Sai com código 0 se tudo passou. Os links "abertos no navegador" só são anotados.

use crate::state::AppState;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Listener, Manager};

/// Links que iriam para o navegador.
static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Respostas dos scripts do autoteste nas janelas locais (evento
/// `papeo-selftest`).
static JS_REPLIES: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Caminhos pedidos ao servidor local.
static REQUESTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

const TEST_ID: &str = "PAPEO_SELFTEST_ID";

/// Pasta temporária com tudo deste autoteste (nada dos dados reais).
pub fn base_dir() -> PathBuf {
    let id = std::env::var(TEST_ID).expect("identificador do autoteste");
    assert!(id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()));
    std::env::temp_dir().join(format!("papeo-selftest-{id}"))
}

/// O WebView2 mantém arquivos abertos até depois de sair do laço de eventos.
/// Só quem criou a pasta a remove, após o término do processo do app.
pub fn prepare() -> Instant {
    if std::env::var_os(TEST_ID).is_some() {
        return Instant::now();
    }
    let id = papeo_core::new_item_id();
    let dir = std::env::temp_dir().join(format!("papeo-selftest-{id}"));
    std::fs::create_dir(&dir).expect("criar pasta exclusiva do autoteste");
    let status =
        std::process::Command::new(std::env::current_exe().expect("executável do autoteste"))
            .args(std::env::args_os().skip(1))
            .env(TEST_ID, id)
            .status();
    wait_for(
        "remover o perfil do autoteste",
        Duration::from_secs(5),
        || match std::fs::remove_dir_all(&dir) {
            Ok(()) => true,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        },
    )
    .expect("limpar perfil temporário");
    std::process::exit(status.expect("executar autoteste").code().unwrap_or(1));
}

/// Raiz (PEM) dos servidores de e-mail falsos; o IMAP e o SMTP do app
/// confiam nela só no autoteste (`mail::connect`, `mailbox::smtp_send`).
static TLS_ROOT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn tls_root() -> Option<&'static str> {
    TLS_ROOT.get().map(String::as_str)
}

/// Data civil (UTC) de `days` dias desde 1970-01-01.
fn civil(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    (year, month, day)
}

/// Certificado de `localhost` assinado por uma raiz feita agora, válido de
/// ontem a depois de amanhã (o macOS recusa certificado de servidor com
/// validade longa). Guarda a raiz em [`TLS_ROOT`] e devolve a configuração
/// do servidor. Nada vai para o cofre de chaves do sistema.
fn tls_server() -> Result<std::sync::Arc<rustls::ServerConfig>, String> {
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
        KeyUsagePurpose,
    };
    let err = |e: rcgen::Error| e.to_string();
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs() as i64
        / 86_400;
    let date = |days: i64| {
        let (y, m, d) = civil(days);
        rcgen::date_time_ymd(y, m, d)
    };
    let root_key = KeyPair::generate().map_err(err)?;
    let mut root = CertificateParams::new(Vec::<String>::new()).map_err(err)?;
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    root.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    root.distinguished_name
        .push(DnType::CommonName, "Papeo autoteste");
    root.not_before = date(today - 1);
    root.not_after = date(today + 2);
    let root = root.self_signed(&root_key).map_err(err)?;
    let key = KeyPair::generate().map_err(err)?;
    let mut leaf = CertificateParams::new(vec!["localhost".to_owned()]).map_err(err)?;
    leaf.distinguished_name
        .push(DnType::CommonName, "localhost");
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    leaf.not_before = date(today - 1);
    leaf.not_after = date(today + 2);
    let leaf = leaf.signed_by(&key, &root, &root_key).map_err(err)?;
    // `ring` (sem pós-quântico, por isso obsoleto no rustls): basta para o
    // teste e compila sem CMake/NASM no Windows, ao contrário do aws-lc-rs.
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .map_err(|e| e.to_string())?;
    let _ = TLS_ROOT.set(root.pem());
    Ok(std::sync::Arc::new(config))
}

/// TLS do lado do servidor sobre uma conexão aceita (o aperto de mão
/// acontece na primeira leitura).
fn tls_accept(
    config: &std::sync::Arc<rustls::ServerConfig>,
    stream: std::net::TcpStream,
) -> Option<rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let conn = rustls::ServerConnection::new(config.clone()).ok()?;
    Some(rustls::StreamOwned::new(conn, stream))
}

/// No lugar do navegador: só anota.
pub fn opened(url: &str) {
    lock(&OPENED).push(url.to_owned());
}

const SERVICE_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Autoteste</title><body>
<script>
// "Outro site": a mesma máquina noutra porta (origem diferente).
const other = "http://127.0.0.1:" + new URLSearchParams(location.search).get("other");
let cancelAll = false;
// Como o WhatsApp: cancela todo clique em link e trata por conta própria.
document.addEventListener("click", (e) => { if (cancelAll && e.target.closest("a")) e.preventDefault(); }, true);
const anchor = (href) => {
  const a = document.createElement("a");
  a.href = href; a.target = "_blank"; a.rel = "noopener noreferrer"; a.textContent = href;
  document.body.appendChild(a);
  return a;
};
window.runCase = (c) => {
  cancelAll = c === "whatsapp" || c === "internal";
  if (c === "anchor") anchor(other + "/anchor").click();
  if (c === "whatsapp") {
    const a = anchor(other + "/whatsapp");
    a.addEventListener("click", () => setTimeout(() => {
      const hidden = anchor(other + "/whatsapp");
      hidden.style.display = "none";
      hidden.click();
      hidden.remove();
    }, 300));
    a.click();
  }
  if (c === "blank") { const w = window.open(""); w.opener = null; w.location = other + "/blank"; }
  if (c === "direct") window.open(other + "/direct", "_blank", "noopener");
  if (c === "internal") anchor("https://wa.me/5585999999999").click();
  if (c === "preview") anchor(other + "/target?preview").click();
  if (c === "attachment") {
    const a = document.createElement("a");
    a.href = "/anexo.pdf"; a.download = "anexo.pdf";
    document.body.appendChild(a);
    a.click();
  }
  // Lista de conversas como a do WhatsApp: "Ana" sem contador (lida),
  // "Bruno" com contador.
  if (c === "list") {
    const pane = document.createElement("div");
    pane.id = "pane-side";
    pane.innerHTML =
      '<div role="row"><span title="Ana">Ana</span></div>' +
      '<div role="row"><span title="Bruno">Bruno</span><span aria-label="2 mensagens não lidas">2</span></div>';
    document.body.appendChild(pane);
  }
};
addEventListener("load", () => fetch("/loaded"));
</script>"#;

/// PDF mínimo de uma página em branco.
const ATTACHMENT_PDF: &str = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";

const TARGET_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Alvo da prévia</title><h1>Alvo</h1>
<script>
if (location.pathname + location.search === "/target?preview") {
  addEventListener("load", () => fetch("/preview-loaded"));
}
</script>"#;

fn serve(listener: TcpListener) {
    // Uma thread por conexão: o WebKit abre conexões antecipadas que podem
    // nunca mandar pedido, e não podem travar as outras.
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || respond(stream));
    }
}

fn respond(stream: std::net::TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.is_empty() {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
    lock(&REQUESTS).push(path.clone());
    let (body, headers) = if path == "/" || path.starts_with("/?") {
        (SERVICE_PAGE, "Content-Type: text/html; charset=utf-8")
    } else if path == "/anexo.pdf" {
        (
            ATTACHMENT_PDF,
            "Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"anexo.pdf\"",
        )
    } else {
        (TARGET_PAGE, "Content-Type: text/html; charset=utf-8")
    };
    let mut stream = &stream;
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\n{headers}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
}

fn wait_for(what: &str, timeout: Duration, mut ok: impl FnMut() -> bool) -> Result<(), String> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("tempo esgotado esperando: {what}"))
}

fn count_opened(suffix: &str) -> usize {
    lock(&OPENED).iter().filter(|u| u.ends_with(suffix)).count()
}

fn eval(app: &AppHandle, label: &str, js: &str) -> Result<(), String> {
    app.get_webview(label)
        .ok_or_else(|| format!("webview {label} não existe"))?
        .eval(js)
        .map_err(|e| e.to_string())
}

/// Roda um caso de link e confere quantas vezes ele foi para o navegador.
fn link_case(
    app: &AppHandle,
    id: &str,
    case: &str,
    suffix: &str,
    want: usize,
) -> Result<(), String> {
    eval(app, id, &format!("runCase({case:?})"))?;
    if want > 0 {
        wait_for(
            &format!("{case}: link aberto"),
            Duration::from_secs(10),
            || count_opened(suffix) >= want,
        )?;
    }
    // Tempo para uma abertura repetida (o clique invisível vem depois).
    std::thread::sleep(Duration::from_millis(1500));
    let got = count_opened(suffix);
    if got != want {
        return Err(format!("{case}: aberto {got} vez(es), esperado {want}"));
    }
    println!("SELFTEST ok   {case}");
    Ok(())
}

fn run(app: &AppHandle) -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let other = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let other_port = other.local_addr().map_err(|e| e.to_string())?.port();
    std::thread::spawn(move || serve(listener));
    std::thread::spawn(move || serve(other));

    let service = papeo_core::Service::new(
        papeo_core::ServiceKind::Custom,
        Some("Autoteste".into()),
        Some(format!("http://127.0.0.1:{port}/?other={other_port}")),
    )?;
    let id = service.id.clone();
    app.state::<AppState>().update(|inner| {
        inner.config.services.push(service);
        Ok(())
    })?;
    crate::webviews::activate(app, Some(id.clone()))?;
    wait_for("página da conta carregar", Duration::from_secs(30), || {
        lock(&REQUESTS).iter().any(|p| p == "/loaded")
    })?;
    println!("SELFTEST ok   conta de teste carregada");

    link_case(app, &id, "anchor", "/anchor", 1)?;
    link_case(app, &id, "whatsapp", "/whatsapp", 1)?;
    link_case(app, &id, "blank", "/blank", 1)?;
    link_case(app, &id, "direct", "/direct", 1)?;
    link_case(app, &id, "internal", "wa.me/5585999999999", 0)?;

    // Não lidas seguindo a lista do site.
    {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        let old = crate::state::now_secs() - 60;
        for title in ["Ana", "Bruno"] {
            inner.push_recent(
                &id,
                title,
                crate::state::ChatMessage {
                    body: "Oi".into(),
                    at: old,
                    mine: false,
                },
            );
        }
    }
    eval(app, &id, "runCase('list')")?;
    let unread = |title: &str| {
        crate::state::snapshot(app)
            .recent
            .iter()
            .find(|v| v.chat == title)
            .map(|v| v.unread)
    };
    wait_for(
        "lista do site marcar Ana como lida",
        Duration::from_secs(15),
        || unread("Ana") == Some(false),
    )
    .map_err(|e| {
        let recent: Vec<_> = crate::state::snapshot(app)
            .recent
            .iter()
            .map(|v| (v.chat.clone(), v.unread))
            .collect();
        format!("{e} (recentes: {recent:?})")
    })?;
    if unread("Bruno") != Some(true) {
        return Err("lista: Bruno, com contador, deixou de ser não lida".into());
    }
    println!("SELFTEST ok   não lidas seguem a lista do site");

    // Prévia: abre com o link e fecha com ⌘W/Ctrl+W vindo da página.
    app.state::<AppState>().update(|inner| {
        inner.config.settings.open_links = papeo_core::LinkTarget::Preview;
        Ok(())
    })?;
    eval(app, &id, "runCase('preview')")?;
    wait_for("prévia abrir o link", Duration::from_secs(15), || {
        // O WebView2 pode pedir a URL antes de o Tauri registrar a webview.
        let page_ready = app.get_webview("preview-page").is_some();
        let requests = lock(&REQUESTS);
        page_ready
            && requests.iter().any(|p| p == "/target?preview")
            && requests.iter().any(|p| p == "/preview-loaded")
    })
    .map_err(|e| {
        format!(
            "{e} (janela: {}, página: {:?}, pedidos: {:?}, navegador: {:?})",
            app.get_window(crate::preview::PREVIEW).is_some(),
            app.get_webview("preview-page")
                .map(|w| w.url().map(|u| u.to_string())),
            lock(&REQUESTS),
            lock(&OPENED)
        )
    })?;
    if count_opened("/target?preview") != 0 {
        return Err("prévia: o link também foi para o navegador".into());
    }
    println!("SELFTEST ok   prévia abriu o link");
    eval(
        app,
        "preview-page",
        r#"dispatchEvent(new KeyboardEvent("keydown", { key: "w", metaKey: true, ctrlKey: true, bubbles: true }))"#,
    )?;
    wait_for(
        "prévia fechar com ⌘W/Ctrl+W",
        Duration::from_secs(10),
        || app.get_window(crate::preview::PREVIEW).is_none(),
    )?;
    println!("SELFTEST ok   prévia fechou pelo atalho");

    open_with_case(app)?;
    editor_case(app)?;
    writer_case(app)?;
    pdf_case(app)?;
    pdf_long_case(app)?;
    attachment_case(app, &id)?;
    mail_cases(app)
}

/// Editor de planilhas na webview real (spec 35): a janela chama os
/// comandos pela capability `sheets`, a edição recalcula e "Salvar" grava
/// o `.xlsx`; num `.csv`, salvar sem confirmar não grava (`csvConfirm`) e
/// confirmado grava os valores; o bloqueio esconde a janela.
fn editor_case(app: &AppHandle) -> Result<(), String> {
    let dir = base_dir().join("editor");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let xlsx = dir.join("conta.xlsx");
    let csv = dir.join("lista.csv");
    std::fs::write(&xlsx, papeo_office::blank_xlsx("Plan1")).map_err(|e| e.to_string())?;
    std::fs::write(&csv, "nome;qtd\nCaneta;3\n").map_err(|e| e.to_string())?;
    let read = |p: &std::path::Path| std::fs::read(p).unwrap_or_default();

    // Abre e devolve o rótulo da janela nova.
    let open = |path: &std::path::Path| -> Result<String, String> {
        let before: Vec<String> = crate::sheets::windows(app)
            .iter()
            .map(|w| w.label().to_string())
            .collect();
        crate::sheets::open_requested(app, vec![path.to_path_buf()]);
        let mut label = None;
        wait_for("janela da planilha", Duration::from_secs(20), || {
            label = crate::sheets::windows(app)
                .iter()
                .map(|w| w.label().to_string())
                .find(|l| !before.contains(l));
            label.is_some()
        })?;
        label.ok_or_else(|| "janela da planilha".to_string())
    };
    // Repete o script até o arquivo mudar (a página pode ainda estar
    // carregando na primeira vez).
    let until_written = |label: &str, js: &str, path: &std::path::Path, what: &str| {
        let old = read(path);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            eval(app, label, js)?;
            if wait_for(what, Duration::from_secs(2), || read(path) != old).is_ok() {
                return Ok(());
            }
        }
        Err(format!(
            "tempo esgotado esperando: {what} (respostas da página: {:?})",
            lock(&JS_REPLIES)
        ))
    };
    const INVOKE: &str = "window.__TAURI_INTERNALS__.invoke";
    // O resultado de cada script volta como evento: uma falha mostra o
    // erro do comando em vez de só esgotar o tempo.
    let report = |js: String| {
        format!(
            r#"try {{ {js}.then((r) => {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "ok " + JSON.stringify(r) }}), (e) => {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "erro " + String(e) }})); }} catch (e) {{ {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "exceção " + String(e) }}); }}"#
        )
    };
    lock(&JS_REPLIES).clear();
    let listener = app.listen_any("papeo-selftest", |event| {
        lock(&JS_REPLIES).push(event.payload().to_string());
    });

    let label = open(&xlsx)?;
    until_written(
        &label,
        &report(format!(
            r#"{INVOKE}("sheet_set", {{ sheet: 0, r: 0, c: 0, text: "=2*21" }}).then(() => {INVOKE}("sheet_save", {{ sheet: 0, csvOk: false }}))"#
        )),
        &xlsx,
        "planilha salva pelo editor",
    )?;
    let wb = papeo_office::Workbook::open(read(&xlsx)).map_err(|e| e.to_string())?;
    let a1 = wb.cell(0, 1, 1).ok_or("A1 vazia no arquivo salvo")?;
    if a1.formula != Some("2*21") || a1.value != papeo_office::CellValue::Number(42.0) {
        return Err(format!(
            "A1 salva errada: {:?} = {:?}",
            a1.formula, a1.value
        ));
    }
    println!("SELFTEST ok   editor: edição recalculada e salva no .xlsx");

    // Bloqueio (R23): a janela some e volta.
    let window = app
        .get_webview_window(&label)
        .ok_or("janela da planilha sumiu")?;
    let set_locked = |locked: bool| {
        app.state::<AppState>().lock().locked = locked;
        crate::webviews::apply_layout(app);
    };
    set_locked(true);
    let hidden = wait_for(
        "planilha esconder no bloqueio",
        Duration::from_secs(5),
        || !window.is_visible().unwrap_or(true),
    );
    set_locked(false);
    hidden?;
    wait_for(
        "planilha voltar no desbloqueio",
        Duration::from_secs(5),
        || window.is_visible().unwrap_or(false),
    )?;
    println!("SELFTEST ok   editor: bloqueio esconde e devolve a janela");

    // CSV (R26): sem confirmar não grava; confirmado grava os valores.
    let label = open(&csv)?;
    // A página precisa ter carregado para a tentativa sem confirmação valer.
    std::thread::sleep(Duration::from_secs(3));
    let before = read(&csv);
    eval(
        app,
        &label,
        &report(format!(
            r#"{INVOKE}("sheet_set", {{ sheet: 0, r: 1, c: 1, text: "7" }}).then(() => {INVOKE}("sheet_save", {{ sheet: 0, csvOk: false }}))"#
        )),
    )?;
    std::thread::sleep(Duration::from_secs(3));
    if read(&csv) != before {
        return Err("csv: gravou sem a confirmação".into());
    }
    until_written(
        &label,
        &report(format!(
            r#"{INVOKE}("sheet_set", {{ sheet: 0, r: 1, c: 1, text: "7" }}).then(() => {INVOKE}("sheet_save", {{ sheet: 0, csvOk: true }}))"#
        )),
        &csv,
        "csv salvo depois da confirmação",
    )?;
    let text = String::from_utf8(read(&csv)).map_err(|e| e.to_string())?;
    let sep = if text.contains(';') { ';' } else { ',' };
    if text != format!("\u{FEFF}nome{sep}qtd\r\nCaneta{sep}7\r\n") {
        return Err(format!("csv salvo errado: {text:?}"));
    }
    println!("SELFTEST ok   editor: csv só grava depois da confirmação");

    app.unlisten(listener);
    for w in crate::sheets::windows(app) {
        let _ = w.destroy();
    }
    Ok(())
}

/// Documento de texto na webview real (spec 50): "Abrir com" de um `.docx`
/// abre a janela `writer-*`, que lê o documento (`writer_doc`), guarda uma
/// edição com um parágrafo novo (`writer_apply`) e salva no arquivo
/// (`writer_save`); o bloqueio (R24) esconde a janela e o desbloqueio a
/// devolve; fechar libera o registro (R27).
fn writer_case(app: &AppHandle) -> Result<(), String> {
    use papeo_office::docx::{Block, Document, Edit, Inline};
    let dir = base_dir().join("writer");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("carta.docx");
    let blank = Document::blank("pt-BR").map_err(|e| e.to_string())?;
    let bytes = blank
        .save(&Edit::unchanged(blank.body()))
        .map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let read = || std::fs::read(&path).unwrap_or_default();

    let before = crate::writer::windows(app).len();
    crate::sheets::open_requested(app, vec![path.clone()]);
    let mut label = None;
    wait_for("janela do documento", Duration::from_secs(20), || {
        label = crate::writer::windows(app)
            .iter()
            .map(|w| w.label().to_string())
            .find(|l| l.starts_with(crate::writer::PREFIX));
        crate::writer::windows(app).len() > before
    })?;
    let label = label.ok_or("janela do documento")?;

    const INVOKE: &str = "window.__TAURI_INTERNALS__.invoke";
    lock(&JS_REPLIES).clear();
    let listener = app.listen_any("papeo-selftest", |event| {
        lock(&JS_REPLIES).push(event.payload().to_string());
    });
    let js = format!(
        r#"try {{ {INVOKE}("writer_doc").then((d) => {INVOKE}("writer_apply", {{ body: [...d.body.map((b) => ({{ t: "keep", id: b.id }})), {{ t: "p", from: null, style: null, fmt: null, list: null, items: [{{ t: "text", text: "Olá do autoteste", f: {{ bold: true }}, link: null, from: null }}] }}] }})).then(() => {INVOKE}("writer_save", {{ force: null }})).then((r) => {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "ok " + JSON.stringify(r) }}), (e) => {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "erro " + String(e) }})); }} catch (e) {{ {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "exceção " + String(e) }}); }}"#
    );
    // Repete até o arquivo mudar (a página pode ainda estar carregando).
    let old = read();
    let start = Instant::now();
    let mut written = false;
    while start.elapsed() < Duration::from_secs(30) {
        eval(app, &label, &js)?;
        if wait_for("documento salvo", Duration::from_secs(2), || read() != old).is_ok() {
            written = true;
            break;
        }
    }
    app.unlisten(listener);
    if !written {
        return Err(format!(
            "tempo esgotado esperando o documento salvo (respostas da página: {:?})",
            lock(&JS_REPLIES)
        ));
    }
    let saved = Document::open(read()).map_err(|e| e.to_string())?;
    let found = saved.body().iter().any(|b| {
        match b {
        Block::Paragraph(p) => p.items.iter().any(|i| {
            matches!(i, Inline::Text { text, fmt, .. } if text == "Olá do autoteste" && fmt.bold)
        }),
        _ => false,
    }
    });
    if !found {
        return Err("documento salvo sem o parágrafo novo em negrito".into());
    }
    println!("SELFTEST ok   documento: abre, guarda a edição e salva o .docx");

    // Etapa 4: digitar pela tela (o `beforeinput` vira operação no modelo,
    // que vai ao backend na pausa) e salvar. A tela não conhece a edição
    // mandada direto acima: o arquivo fica com o que ela mostra.
    // A página pode ainda não ter desenhado: espera o parágrafo até 10 s.
    lock(&JS_REPLIES).clear();
    let listener = app.listen_any("papeo-selftest", |event| {
        lock(&JS_REPLIES).push(event.payload().to_string());
    });
    let typing = format!(
        r#"const go = (n) => {{ try {{ const b = document.querySelector(".w-body"); const p = b && b.querySelector(".w-p"); if (!p && n < 100) return setTimeout(() => go(n + 1), 100); if (!p) throw new Error("sem parágrafo"); b.focus(); const r = document.createRange(); r.selectNodeContents(p); r.collapse(false); const s = getSelection(); s.removeAllRanges(); s.addRange(r); b.dispatchEvent(new InputEvent("beforeinput", {{ inputType: "insertText", data: "Digitado na tela", bubbles: true, cancelable: true }})); setTimeout(() => {INVOKE}("writer_save", {{ force: null }}).then((r) => {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "ok " + JSON.stringify(r) }}), (e) => {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "erro " + String(e) }})), 800); }} catch (e) {{ {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "exceção " + String(e) }}); }} }}; go(0);"#
    );
    let old = read();
    eval(app, &label, &typing)?;
    let typed = wait_for("documento salvo pela tela", Duration::from_secs(25), || {
        read() != old
    });
    app.unlisten(listener);
    typed.map_err(|e| format!("{e} (respostas da página: {:?})", lock(&JS_REPLIES)))?;
    let saved = Document::open(read()).map_err(|e| e.to_string())?;
    let first = saved.body().iter().find_map(|b| match b {
        Block::Paragraph(p) => Some(
            p.items
                .iter()
                .filter_map(|i| match i {
                    Inline::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<String>(),
        ),
        _ => None,
    });
    if first.as_deref() != Some("Digitado na tela") {
        return Err(format!("texto digitado na tela não foi salvo: {first:?}"));
    }
    println!("SELFTEST ok   documento: digitar na tela e salvar grava o .docx");

    // PDF (R18): o documento como está, paginado, com o texto pesquisável;
    // "Imprimir" abre o mesmo PDF no leitor.
    let (pdf, _, _) = crate::writer::render_pdf(&label)?;
    let pdf_doc = papeo_pdf::Document::open(pdf.clone()).map_err(|e| format!("{e:?}"))?;
    let page = pdf_doc.page_plain_text(0).map_err(|e| format!("{e:?}"))?;
    if pdf_doc.page_count() < 1 || !page.contains("Digitado na tela") {
        return Err(format!("PDF do documento sem o texto: {page:?}"));
    }
    let readers: Vec<String> = crate::pdf::windows(app)
        .iter()
        .map(|w| w.label().to_string())
        .collect();
    crate::pdf::open_generated(app, pdf, "Documento.pdf".into(), false)?;
    let mut reader = None;
    wait_for(
        "PDF do documento abrir no leitor",
        Duration::from_secs(20),
        || {
            reader = crate::pdf::windows(app)
                .into_iter()
                .find(|w| !readers.contains(&w.label().to_string()));
            reader.is_some()
        },
    )?;
    if let Some(w) = reader {
        let _ = w.destroy();
    }
    println!("SELFTEST ok   documento: PDF paginado com o texto e aberto no leitor para imprimir");

    let window = app
        .get_webview_window(&label)
        .ok_or("janela do documento sumiu")?;
    let set_locked = |locked: bool| {
        app.state::<AppState>().lock().locked = locked;
        crate::webviews::apply_layout(app);
    };
    set_locked(true);
    let hidden = wait_for(
        "documento esconder no bloqueio",
        Duration::from_secs(5),
        || !window.is_visible().unwrap_or(true),
    );
    set_locked(false);
    hidden?;
    wait_for(
        "documento voltar no desbloqueio",
        Duration::from_secs(5),
        || window.is_visible().unwrap_or(false),
    )?;
    println!("SELFTEST ok   documento: bloqueio esconde e devolve a janela");

    let _ = window.destroy();
    wait_for(
        "registro do documento liberado",
        Duration::from_secs(5),
        || crate::writer::windows(app).len() == before,
    )?;
    println!("SELFTEST ok   documento: fechar libera a janela");
    Ok(())
}

/// Leitor de PDF (spec 36): abre um PDF, a janela pede a imagem da página
/// pelo protocolo `papeo-pdf` e a recebe; outra webview não; fechar a janela
/// encerra o processo trabalhador, e a queda dele avisa a janela. A CSP não
/// deixa o `fetch` chegar ao protocolo (só `img-src` o libera), então a
/// webview pede por `<img>` e o status e o tipo da resposta saem de `serve`,
/// a mesma função que o protocolo usa.
/// R15, R17: PDF de 500 páginas. Abre, desenha páginas espalhadas pelo
/// documento e confere que a memória do trabalhador não cresce com o que
/// já foi visto; fechar encerra o processo. O tempo de 2 s é medido em
/// release no teste ignorado do `papeo-pdf` (aqui o build é de depuração).
fn pdf_long_case(app: &AppHandle) -> Result<(), String> {
    let dir = base_dir().join("pdf");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("longo.pdf");
    std::fs::write(&file, crate::pdf_worker::long_pdf(500)).map_err(|e| e.to_string())?;
    let before: Vec<String> = crate::pdf::windows(app)
        .iter()
        .map(|w| w.label().to_string())
        .collect();
    let start = Instant::now();
    crate::pdf::open_path(app, file)?;
    let mut found = None;
    wait_for("pdf longo: janela abrir", Duration::from_secs(20), || {
        found = crate::pdf::windows(app)
            .iter()
            .map(|w| w.label().to_string())
            .find(|l| !before.contains(l));
        found.is_some()
    })?;
    let label = found.ok_or("pdf longo: janela não abriu")?;
    // A janela aberta também desenha páginas e miniaturas: com a fila cheia o
    // app responde 503 e a janela tenta de novo; o teste faz o mesmo.
    let page = |i: usize| -> Result<(), String> {
        let mut tries = 0;
        loop {
            let r = crate::pdf::serve(&label, &format!("/{label}/{i}/1.png"));
            if r.status() == 200 && r.body().starts_with(b"\x89PNG") {
                return Ok(());
            }
            tries += 1;
            if r.status() != 503 || tries >= 50 {
                return Err(format!("pdf longo: página {i} → {}", r.status()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    page(0)?;
    let first = start.elapsed();
    let pid = crate::pdf::worker_pid(&label).ok_or("pdf longo: sem trabalhador")?;
    let memory = || -> u64 {
        let Ok(mut system) = sysinfo::System::new() else {
            return 0;
        };
        let pid = sysinfo::Pid::from_u32(pid);
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[pid]),
            true,
            sysinfo::ProcessRefreshKind::nothing().with_memory(),
        );
        system.process(pid).map_or(0, |p| p.memory())
    };
    // Aquece (fontes, tabelas) e mede; depois percorre o documento.
    for i in 1..20 {
        page(i)?;
    }
    let warm = memory();
    for i in (20..500).step_by(4) {
        page(i)?;
    }
    page(499)?;
    let after = memory();
    const MB: u64 = 1024 * 1024;
    println!(
        "SELFTEST info pdf longo: 1ª página em {first:?} (depuração); trabalhador {} MB → {} MB após 140 páginas",
        warm / MB,
        after / MB
    );
    if warm == 0 || after > warm + 64 * MB {
        return Err(format!(
            "pdf longo: memória do trabalhador cresceu de {} MB para {} MB",
            warm / MB,
            after / MB
        ));
    }
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.destroy();
    }
    wait_for(
        "pdf longo: trabalhador encerrar",
        Duration::from_secs(10),
        || crate::pdf::worker_pid(&label).is_none(),
    )?;
    println!("SELFTEST ok   pdf: 500 páginas abrem; memória do trabalhador estável ao percorrer");
    Ok(())
}

fn pdf_case(app: &AppHandle) -> Result<(), String> {
    let dir = base_dir().join("pdf");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("exemplo.pdf");
    let crash = dir.join("queda.pdf");
    std::fs::write(&file, crate::pdf_worker::sample_pdf()).map_err(|e| e.to_string())?;
    std::fs::write(&crash, crate::pdf_worker::sample_pdf()).map_err(|e| e.to_string())?;
    let labels = || -> Vec<String> {
        crate::pdf::windows(app)
            .iter()
            .map(|w| w.label().to_string())
            .collect()
    };
    let open = |path: &std::path::Path| -> Result<String, String> {
        let before = labels();
        crate::pdf::open_path(app, path.to_path_buf())?;
        let mut label = None;
        wait_for("janela do PDF", Duration::from_secs(20), || {
            label = labels().into_iter().find(|l| !before.contains(l));
            label.is_some()
        })?;
        label.ok_or_else(|| "janela do PDF".to_string())
    };
    // O processo existe? Com `kill`, também o derruba.
    let alive = |pid: u32, kill: bool| -> bool {
        let Ok(mut system) = sysinfo::System::new() else {
            return false;
        };
        let pid = sysinfo::Pid::from_u32(pid);
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[pid]),
            true,
            sysinfo::ProcessRefreshKind::nothing(),
        );
        system
            .process(pid)
            .is_some_and(|p| if kill { p.kill() } else { true })
    };
    const INVOKE: &str = "window.__TAURI_INTERNALS__.invoke";
    lock(&JS_REPLIES).clear();
    let listener = app.listen_any("papeo-selftest", |event| {
        lock(&JS_REPLIES).push(event.payload().to_string());
    });
    let failures: std::sync::Arc<Mutex<Vec<String>>> = Default::default();
    let failed_listener = {
        let failures = failures.clone();
        app.listen_any(crate::pdf::WORKER_FAILED, move |event| {
            lock(&failures).push(event.payload().to_string());
        })
    };

    let label = open(&file)?;
    // O mesmo arquivo de novo traz a janela, sem abrir outra.
    crate::pdf::open_path(app, file.clone())?;
    if labels().len() != 1 {
        return Err(format!(
            "pdf: o mesmo arquivo abriu outra janela: {:?}",
            labels()
        ));
    }
    let pid = crate::pdf::worker_pid(&label).ok_or("pdf: janela sem trabalhador")?;
    if !alive(pid, false) {
        return Err("pdf: o processo trabalhador não está rodando".into());
    }

    // Protocolo: a janela dona recebe o PNG; outras webviews, 403.
    let path = format!("/{label}/0/1.png");
    let ok = crate::pdf::serve(&label, &path);
    let content_type = ok
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    if ok.status() != 200 || content_type != "image/png" || !ok.body().starts_with(b"\x89PNG") {
        return Err(format!(
            "pdf: resposta da própria janela: {} {content_type}",
            ok.status()
        ));
    }
    for (webview, path, status) in [
        (crate::state::UI_WEBVIEW, path.clone(), 403),
        (label.as_str(), format!("/{label}/0/7.png"), 400),
        (label.as_str(), format!("/{label}/1/1.png"), 404),
    ] {
        let got = crate::pdf::serve(webview, &path).status();
        if got != status {
            return Err(format!(
                "pdf: {webview} {path}: esperava {status}, veio {got}"
            ));
        }
    }
    println!("SELFTEST ok   pdf: protocolo responde PNG à janela dona e recusa as outras");

    // Na webview real: a janela dona carrega a imagem; a principal, não.
    let ask = |webview: &str, tag: &str, expect: &str| -> Result<(), String> {
        let js = format!(
            r#"(() => {{ const img = new Image(); const done = (s) => {INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "pdf-img {tag} " + s }}); img.onload = () => done("ok " + img.naturalWidth + "x" + img.naturalHeight); img.onerror = () => done("erro"); img.src = "{base}/{label}/0/1.png?" + Date.now(); }})()"#,
            base = crate::pdf::IMAGE_BASE
        );
        let marker = format!("pdf-img {tag} ");
        let found = || {
            lock(&JS_REPLIES)
                .iter()
                .find(|r| r.contains(&marker))
                .cloned()
        };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(40) {
            eval(app, webview, &js)?;
            if wait_for("resposta da página", Duration::from_secs(3), || {
                found().is_some()
            })
            .is_ok()
            {
                let reply = found().unwrap_or_default();
                return if reply.contains(&format!("{marker}{expect}")) {
                    Ok(())
                } else {
                    Err(format!("pdf: {tag}: esperava {expect:?}, veio {reply}"))
                };
            }
        }
        Err(format!(
            "pdf: {tag}: a webview não respondeu ({:?})",
            lock(&JS_REPLIES)
        ))
    };
    ask(&label, "dona", "ok 200x300")?;
    ask(crate::state::UI_WEBVIEW, "outra", "erro")?;
    println!("SELFTEST ok   pdf: a janela carrega a página 1; a principal não");

    // Comandos da tarefa 3 pela webview real (ACL incluída): texto, busca,
    // sumário, links e abrir link externo; a principal não os alcança.
    let commands = |webview: &str, tag: &str| -> Result<String, String> {
        let js = format!(
            r#"(async () => {{ const i = {INVOKE}; const r = {{}}; const err = async (f) => {{ try {{ await f(); return "sem erro"; }} catch (e) {{ return String(e); }} }};
try {{
  const t = await i("pdf_text", {{ page: 0 }}); r.text = t.words.map((w) => w.t).join(" ") + "|" + t.lines.length;
  const f = await i("pdf_find", {{ query: "world", from: 0 }}); r.find = f.hits.length + ":" + f.next + ":" + f.hits[0].rects.length;
  const o = await i("pdf_outline"); r.outline = o.map((x) => x.title + "@" + x.page).join();
  const l = await i("pdf_links", {{ page: 0 }}); r.links = l.map((x) => x.uri || "p" + x.page).join();
  await i("pdf_open_link", {{ page: 0, index: 0 }}); r.open = "ok";
  r.internal = await err(() => i("pdf_open_link", {{ page: 0, index: 1 }}));
  r.long = await err(() => i("pdf_find", {{ query: "x".repeat(201), from: 0 }}));
  r.range = await err(() => i("pdf_text", {{ page: 9 }}));
  await i("pdf_position", {{ page: 0, zoom: 1.5 }}); const m = await i("pdf_meta"); r.pos = m.position ? m.position.page + "@" + m.position.zoom : "none";
  r.badzoom = await err(() => i("pdf_position", {{ page: 0, zoom: 99 }}));
  r.copy = String(await i("pdf_save_copy"));
}} catch (e) {{ r.err = String(e); }}
{INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "pdf-cmd {tag} " + JSON.stringify(r) }}); }})()"#
        );
        let marker = format!("pdf-cmd {tag} ");
        let found = || {
            lock(&JS_REPLIES)
                .iter()
                .find(|r| r.contains(&marker))
                .cloned()
        };
        eval(app, webview, &js)?;
        wait_for("comandos do PDF", Duration::from_secs(30), || {
            found().is_some()
        })?;
        Ok(found().unwrap_or_default())
    };
    // Navegador (o caso da prévia deixa `Preview`): o link só é anotado.
    app.state::<AppState>().update(|inner| {
        inner.config.settings.open_links = papeo_core::LinkTarget::Browser;
        Ok(())
    })?;
    lock(&OPENED).clear();
    let copy = file.with_file_name("copia-salva.pdf");
    let _ = std::fs::remove_file(&copy);
    // Sem extensão: o app acrescenta `.pdf`.
    *lock(&crate::pdf::SAVE_TARGET) = Some(file.with_file_name("copia-salva"));
    let reply = commands(&label, "dona")?;
    for expect in [
        r#"\"pos\":\"0@1.5\""#,
        r#"\"badzoom\":\"badZoom\""#,
        "copia-salva.pdf",
        r#"\"text\":\"Hello World|1\""#,
        r#"\"find\":\"1:null:1\""#,
        r#"\"outline\":\"Inicio@0\""#,
        r#"\"links\":\"https://example.com/,p0\""#,
        r#"\"open\":\"ok\""#,
        r#"\"internal\":\"badLink\""#,
        r#"\"long\":\"queryTooLong\""#,
        r#"\"range\":\"pageOutOfRange\""#,
    ] {
        if !reply.contains(expect) {
            return Err(format!("pdf: comandos: faltou {expect} em {reply}"));
        }
    }
    if std::fs::read(&copy).ok() != std::fs::read(&file).ok() {
        return Err("pdf: a cópia salva não é igual ao original".into());
    }
    if !lock(&OPENED).iter().any(|u| u == "https://example.com/") {
        return Err(format!("pdf: link externo não abriu: {:?}", lock(&OPENED)));
    }
    let reply = commands(crate::state::UI_WEBVIEW, "outra")?;
    if !reply.contains(r#"\"err\""#) || reply.contains("Hello") {
        return Err(format!(
            "pdf: a janela principal alcançou pdf_text: {reply}"
        ));
    }
    println!("SELFTEST ok   pdf: texto, busca, sumário e links pela janela; link externo abre");
    println!("SELFTEST ok   pdf: posição gravada volta no pdf_meta; cópia salva igual ao original");

    // Edição (spec 37, tarefa 3) pela webview real: lista de operações,
    // desfazer/refazer, salvar no arquivo, mudança no disco, queda do
    // trabalhador, "Salvar como" e a pergunta ao fechar.
    let script = |webview: &str, tag: &str, body: &str| -> Result<String, String> {
        let js = format!(
            r#"(async () => {{ const i = {INVOKE}; const r = {{}}; const err = async (f) => {{ try {{ await f(); return "sem erro"; }} catch (e) {{ return String(e); }} }};
const c = (page, x) => ({{ op: "cover", page, rect: {{ x, y: 10, w: 50, h: 20 }}, color: {{ r: 1, g: 0, b: 0 }} }});
try {{ {body} }} catch (e) {{ r.err = String(e); }}
{INVOKE}("plugin:event|emit", {{ event: "papeo-selftest", payload: "pdf-edit {tag} " + JSON.stringify(r) }}); }})()"#
        );
        let marker = format!("pdf-edit {tag} ");
        let found = || {
            lock(&JS_REPLIES)
                .iter()
                .find(|r| r.contains(&marker))
                .cloned()
        };
        eval(app, webview, &js)?;
        wait_for("edição do PDF", Duration::from_secs(60), || {
            found().is_some()
        })?;
        Ok(found().unwrap_or_default())
    };
    let expect_all = |reply: &str, what: &str, list: &[&str]| -> Result<(), String> {
        match list.iter().find(|e| !reply.contains(**e)) {
            Some(e) => Err(format!("pdf: {what}: faltou {e} em {reply}")),
            None => Ok(()),
        }
    };
    let original = std::fs::read(&file).map_err(|e| e.to_string())?;
    let reply = script(
        &label,
        "a",
        r#"let e = await i("pdf_edit", { op: c(0, 10) }); r.e1 = e.modified + ":" + e.canUndo + ":" + e.canRedo + ":" + e.rev;
  e = await i("pdf_undo"); r.undo = e.modified + ":" + e.canRedo;
  e = await i("pdf_redo"); r.redo = String(e.modified);
  r.bad = await err(() => i("pdf_edit", { op: c(9, 10) }));
  r.bad2 = await err(() => i("pdf_edit", { op: { op: "cover", page: 0 } }));
  e = (await i("pdf_meta")).edit; r.kept = e.rev + ":" + e.canUndo + ":" + e.modified;
  const s = await i("pdf_save", {}); r.save = s.edit.modified + ":" + s.title;"#,
    )?;
    expect_all(
        &reply,
        "editar",
        &[
            r#"\"e1\":\"true:true:false:1\""#,
            r#"\"undo\":\"false:true\""#,
            r#"\"redo\":\"true\""#,
            r#"\"bad\":\"pageOutOfRange\""#,
            r#"\"kept\":\"3:true:true\""#,
            r#"\"save\":\"false:exemplo.pdf\""#,
        ],
    )?;
    if !reply.contains(r#"\"bad2\":\""#) || reply.contains(r#"\"bad2\":\"sem erro\""#) {
        return Err(format!("pdf: operação malformada aceita: {reply}"));
    }
    let saved = std::fs::read(&file).map_err(|e| e.to_string())?;
    // Atualização incremental: o arquivo original fica intacto no começo.
    if saved.len() <= original.len() || !saved.starts_with(&original) {
        return Err("pdf: o arquivo salvo não é o original mais a edição".into());
    }
    println!("SELFTEST ok   pdf: editar, desfazer, refazer; erro não muda a lista; salvar grava incremental");

    // Outro programa mudou o arquivo: salvar recusa; com `force`, grava (e
    // a marca de arquivo vindo da internet continua, R7).
    let mut changed = saved.clone();
    changed.extend_from_slice(b"\n% outro programa\n");
    std::fs::write(&file, &changed).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        let mut zone = file.as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        std::fs::write(
            std::path::PathBuf::from(zone),
            "[ZoneTransfer]\r\nZoneId=3\r\n",
        )
        .map_err(|e| e.to_string())?;
    }
    let reply = script(
        &label,
        "b",
        r#"r.disk = await err(() => i("pdf_save", {}));
  const s = await i("pdf_save", { force: true }); r.force = String(s.edit.modified);"#,
    )?;
    expect_all(
        &reply,
        "mudança no disco",
        &[r#"\"disk\":\"changedOnDisk\""#, r#"\"force\":\"false\""#],
    )?;
    if std::fs::read(&file).ok() != Some(saved.clone()) {
        return Err("pdf: salvar com force não gravou o documento editado".into());
    }
    #[cfg(windows)]
    if !crate::mailbox::is_marked_downloaded(&file) {
        return Err("pdf: salvar tirou a marca de arquivo vindo da internet".into());
    }
    println!("SELFTEST ok   pdf: mudança no disco pede confirmação; a marca da internet fica");

    // Queda do trabalhador depois de editar: a próxima edição refaz o
    // trabalhador com o original e as operações (R28).
    let old = crate::pdf::worker_pid(&label).ok_or("pdf: janela sem trabalhador")?;
    if !alive(old, true) {
        return Err("pdf: não consegui derrubar o trabalhador".into());
    }
    wait_for("trabalhador cair", Duration::from_secs(10), || {
        !alive(old, false)
    })?;
    let reply = script(
        &label,
        "c",
        r#"const e = await i("pdf_edit", { op: c(0, 80) }); r.respawn = e.modified + ":" + e.canUndo;"#,
    )?;
    expect_all(
        &reply,
        "refazer o trabalhador",
        &[r#"\"respawn\":\"true:true\""#],
    )?;
    let new = crate::pdf::worker_pid(&label).ok_or("pdf: sem trabalhador novo")?;
    let png = crate::pdf::serve(&label, &format!("/{label}/0/1.png"));
    if new == old || png.status() != 200 {
        return Err(format!(
            "pdf: depois da queda: pid {old} → {new}, página {}",
            png.status()
        ));
    }
    println!("SELFTEST ok   pdf: queda do trabalhador na edição é refeita com as operações");

    // "Salvar como" (sem extensão: o app acrescenta `.pdf`); a janela passa
    // a editar o arquivo novo.
    let target = dir.join("editado.pdf");
    let _ = std::fs::remove_file(&target);
    *lock(&crate::pdf::SAVE_AS_TARGET) = Some(dir.join("editado"));
    let reply = script(
        &label,
        "d",
        r#"const s = await i("pdf_save_as"); r.as = s.title + ":" + s.edit.modified;
  r.meta = (await i("pdf_meta")).title;"#,
    )?;
    expect_all(
        &reply,
        "salvar como",
        &[
            r#"\"as\":\"editado.pdf:false\""#,
            r#"\"meta\":\"editado.pdf\""#,
        ],
    )?;
    let as_bytes = std::fs::read(&target).map_err(|e| e.to_string())?;
    if !as_bytes.starts_with(&original) || as_bytes.len() <= saved.len() {
        return Err("pdf: o arquivo do Salvar como não tem as duas edições".into());
    }
    if std::fs::read(&file).ok() != Some(saved.clone()) {
        return Err("pdf: Salvar como mexeu no arquivo anterior".into());
    }
    println!("SELFTEST ok   pdf: Salvar como grava o arquivo novo e passa a editá-lo");

    // Interface de anotações (spec 37, tarefa 4) na webview real: liga o
    // modo de edição, desenha um retângulo com o ponteiro, responde à
    // pergunta do autor e confere pelos comandos `pdf_annots`/`pdf_author`.
    let reply = script(
        &label,
        "g",
        r#"const sleep = (ms) => new Promise((res) => setTimeout(res, ms));
  const until = async (f) => { for (let k = 0; k < 100 && !f(); k++) await sleep(100); return f(); };
  const before = (await i("pdf_annots", { page: 0 })).length;
  await i("pdf_set_author", { name: "" });
  document.querySelector('[data-action="edit"]').click();
  await sleep(300);
  document.querySelector('[data-tool="rectangle"]').click();
  await sleep(100);
  const paper = document.querySelector('.paper[data-page="0"]');
  const layer = paper.querySelector(".layer");
  const box = paper.getBoundingClientRect();
  const ev = (type, x, y) => layer.dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: box.left + x, clientY: box.top + y, button: 0, pointerId: 7, isPrimary: true }));
  ev("pointerdown", 20, 20); ev("pointermove", 90, 70); ev("pointerup", 90, 70);
  const after = async () => (await i("pdf_annots", { page: 0 })).length > before;
  for (let k = 0; k < 50 && !(await after()); k++) await sleep(100);
  const l = await i("pdf_annots", { page: 0 });
  const a = l[l.length - 1];
  r.ui = l.length - before + ":" + a.subtype + ":" + (a.kind && a.kind.type) + ":" + a.author;
  r.title = String(await until(() => document.title.endsWith("•")));
  r.author = String(await i("pdf_author"));
  r.set = await i("pdf_set_author", { name: "  Ana\u0007  " });
  r.range = await err(() => i("pdf_annots", { page: 9 }));"#,
    )?;
    expect_all(
        &reply,
        "interface de anotações",
        &[
            r#"\"ui\":\"1:Square:shape:\""#,
            r#"\"title\":\"true\""#,
            r#"\"author\":\"\""#,
            r#"\"set\":\"Ana\""#,
            r#"\"range\":\"pageOutOfRange\""#,
        ],
    )?;
    println!("SELFTEST ok   pdf: modo de edição desenha pela interface; anotações e autor pelos comandos");

    // Fechar com alteração não salva pergunta em vez de fechar (R5); a
    // janela principal não alcança os comandos de edição.
    let asked: std::sync::Arc<Mutex<u32>> = Default::default();
    let ask_listener = {
        let asked = asked.clone();
        app.listen_any(crate::pdf::ASK_CLOSE, move |_| *lock(&asked) += 1)
    };
    let reply = script(
        &label,
        "e",
        r#"await i("pdf_edit", { op: c(0, 140) }); await i("pdf_close", {}); r.close = "ok";"#,
    )?;
    expect_all(&reply, "fechar", &[r#"\"close\":\"ok\""#])?;
    wait_for("pergunta ao fechar", Duration::from_secs(5), || {
        *lock(&asked) > 0
    })?;
    app.unlisten(ask_listener);
    if app.get_webview_window(&label).is_none() || !crate::sheets::any_modified() {
        return Err("pdf: fechar com alteração não salva não perguntou".into());
    }
    let reply = script(
        crate::state::UI_WEBVIEW,
        "f",
        r#"r.edit = await err(() => i("pdf_edit", { op: c(0, 10) })); r.save = await err(() => i("pdf_save", {}));
  r.annots = await err(() => i("pdf_annots", { page: 0 })); r.author = await err(() => i("pdf_set_author", { name: "x" }));
  r.signs = await err(() => i("pdf_signatures", {}));"#,
    )?;
    // Recusa da ACL (não um erro do comando, que viria se ele rodasse).
    if reply.matches("not allowed").count() != 5 {
        return Err(format!(
            "pdf: a janela principal alcançou a edição: {reply}"
        ));
    }
    println!("SELFTEST ok   pdf: fechar com alteração pergunta; a janela principal não edita");
    let pid = new;

    // Fechar a janela encerra o processo.
    let window = app.get_webview_window(&label).ok_or("pdf: janela sumiu")?;
    window.destroy().map_err(|e| e.to_string())?;
    wait_for("janela do PDF fechar", Duration::from_secs(10), || {
        labels().is_empty()
    })?;
    wait_for("trabalhador encerrar", Duration::from_secs(10), || {
        !alive(pid, false)
    })?;
    if crate::pdf::worker_pid(&label).is_some() {
        return Err("pdf: a entrada ficou no registro".into());
    }
    println!("SELFTEST ok   pdf: fechar a janela encerra o trabalhador");

    // Formulário (spec 37, tarefa 5) na webview real: o campo de texto e a
    // caixa viram controles; digitar e clicar gravam pela interface; "Salvar
    // como achatado…" grava a cópia e a janela continua no documento dela.
    let form = dir.join("formulario.pdf");
    let flat = dir.join("achatado.pdf");
    let _ = std::fs::remove_file(&flat);
    std::fs::write(&form, crate::pdf_worker::form_pdf()).map_err(|e| e.to_string())?;
    let label = open(&form)?;
    *lock(&crate::pdf::SAVE_AS_TARGET) = Some(flat.clone());
    let reply = script(
        &label,
        "h",
        r#"const sleep = (ms) => new Promise((res) => setTimeout(res, ms));
  const until = async (f) => { for (let k = 0; k < 100; k++) { const v = await f(); if (v) return v; await sleep(100); } return null; };
  r.form = String((await i("pdf_meta")).form);
  const inp = await until(() => document.querySelector('.form input[aria-label="nome"]'));
  r.order = [...document.querySelectorAll(".form .ctl")].map((e) => e.getAttribute("aria-label")).join(",");
  r.shown = inp ? inp.value : "sem campo";
  inp.focus(); inp.value = "Bruno";
  inp.dispatchEvent(new Event("input", { bubbles: true }));
  inp.dispatchEvent(new Event("change", { bubbles: true }));
  const field = async (n) => (await i("pdf_fields", { page: 0 })).find((f) => f.name === n);
  r.text = (await until(async () => (await field("nome")).text === "Bruno" && "Bruno")) || (await field("nome")).text;
  document.querySelector('.form [role="checkbox"]').click();
  r.state = (await until(async () => (await field("aceito")).state)) || "off";
  r.checked = String(await until(() => document.querySelector('.form [role="checkbox"]').getAttribute("aria-checked") === "true"));
  r.modified = String((await i("pdf_meta")).edit.modified);
  const s = await i("pdf_save_as", { flatten: true });
  r.flat = s.path.endsWith("achatado.pdf") + ":" + (await i("pdf_meta")).title;"#,
    )?;
    expect_all(
        &reply,
        "formulário",
        &[
            r#"\"form\":\"true\""#,
            r#"\"order\":\"nome,aceito\""#,
            r#"\"shown\":\"Ana\""#,
            r#"\"text\":\"Bruno\""#,
            r#"\"state\":\"Sim\""#,
            r#"\"checked\":\"true\""#,
            r#"\"modified\":\"true\""#,
            r#"\"flat\":\"true:formulario.pdf\""#,
        ],
    )?;
    let flat_doc = papeo_pdf::Document::open(std::fs::read(&flat).map_err(|e| e.to_string())?)
        .map_err(|e| format!("pdf: cópia achatada não abre: {e}"))?;
    if flat_doc.has_form() || !flat_doc.fields(0).map_err(|e| e.to_string())?.is_empty() {
        return Err("pdf: a cópia achatada ainda tem formulário".into());
    }
    if std::fs::read(&form).ok() != Some(crate::pdf_worker::form_pdf()) {
        return Err("pdf: a cópia achatada mexeu no arquivo da janela".into());
    }
    // A cópia achatada não vai para o próprio arquivo da janela.
    *lock(&crate::pdf::SAVE_AS_TARGET) = Some(form.clone());
    let reply = script(
        &label,
        "i",
        r#"r.own = await err(() => i("pdf_save_as", { flatten: true }));"#,
    )?;
    expect_all(
        &reply,
        "achatar no próprio arquivo",
        &[r#"\"own\":\"flattenOwnFile\""#],
    )?;
    if std::fs::read(&form).ok() != Some(crate::pdf_worker::form_pdf()) {
        return Err("pdf: a cópia achatada gravou por cima do arquivo da janela".into());
    }
    println!("SELFTEST ok   pdf: formulário preenchido pela interface; cópia achatada sem campos");

    // Assinatura visual e texto em outro alfabeto (spec 37, tarefa 6): a
    // assinatura guardada fica cifrada no disco; o carimbo e o texto viram
    // conteúdo da página, extraível.
    crate::pdf_signatures::init_test(app, &dir);
    let reply = script(
        &label,
        "j",
        r#"const mark = { type: "typed", text: "Ana Souza" };
  r.saved = String((await i("pdf_signature_save", { mark })).length);
  const list = await i("pdf_signatures", {});
  r.listed = list.length + ":" + list[0].mark.text;
  r.bad = await err(() => i("pdf_signature_save", { mark: { type: "typed", text: "" } }));
  await i("pdf_edit", { op: { op: "stamp", page: 0, rect: { x: 20, y: 200, w: 150, h: 40 }, color: { r: 0, g: 0, b: 0.5 }, mark } });
  await i("pdf_edit", { op: { op: "addText", page: 0, at: { x: 10, y: 255 }, text: "Ωμέγα Привет", size: 10, color: { r: 0, g: 0, b: 0 } } });
  const words = (await i("pdf_text", { page: 0 })).words.map((w) => w.t);
  r.words = ["Souza", "Ωμέγα", "Привет"].filter((w) => words.includes(w)).join(",");
  r.cjk = await err(() => i("pdf_edit", { op: { op: "addText", page: 0, at: { x: 10, y: 280 }, text: "日本", size: 12, color: { r: 0, g: 0, b: 0 } } }));"#,
    )?;
    expect_all(
        &reply,
        "assinatura",
        &[
            r#"\"saved\":\"1\""#,
            r#"\"listed\":\"1:Ana Souza\""#,
            r#"\"bad\":\"badSignature\""#,
            r#"\"words\":\"Souza,Ωμέγα,Привет\""#,
            r#"\"cjk\":\"charset\""#,
        ],
    )?;
    let sealed = std::fs::read(dir.join("signatures.bin"))
        .map_err(|e| format!("pdf: assinatura não guardada: {e}"))?;
    if String::from_utf8_lossy(&sealed).contains("Ana") {
        return Err("pdf: a assinatura guardada não está cifrada".into());
    }
    let reply = script(
        &label,
        "k",
        r#"const [s] = await i("pdf_signatures", {}); r.left = String((await i("pdf_signature_delete", { id: s.id })).length);"#,
    )?;
    expect_all(&reply, "excluir assinatura", &[r#"\"left\":\"0\""#])?;
    if dir.join("signatures.bin").exists() {
        return Err("pdf: a lista vazia de assinaturas ficou no disco".into());
    }
    println!("SELFTEST ok   pdf: assinatura guardada cifrada; carimbo e texto em outro alfabeto na página");
    let window = app.get_webview_window(&label).ok_or("pdf: janela sumiu")?;
    window.destroy().map_err(|e| e.to_string())?;
    wait_for(
        "janela do formulário fechar",
        Duration::from_secs(10),
        || labels().is_empty(),
    )?;

    // Troca de texto (spec 37, tarefa 7): o trecho em grego e cirílico da
    // fonte embutida troca na mesma fonte; o de Helvetica é recusado e pode
    // ser coberto e reescrito; apagar área cobre.
    let texto = dir.join("texto.pdf");
    let base =
        papeo_pdf::Document::open(crate::pdf_worker::sample_pdf()).map_err(|e| e.to_string())?;
    let bytes = papeo_pdf::edit::build(
        &base,
        &[papeo_pdf::edit::Op::AddText {
            page: 0,
            at: papeo_pdf::edit::Point { x: 20.0, y: 120.0 },
            text: "Ωμέγα Привет".into(),
            size: 14.0,
            color: papeo_pdf::edit::Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
            },
        }],
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(&texto, bytes).map_err(|e| e.to_string())?;
    let label = open(&texto)?;
    let reply = script(
        &label,
        "l",
        r#"const runs = await i("pdf_text_runs", { page: 0 });
  const g = runs.find((x) => x.text === "Ωμέγα Привет");
  r.found = String(!!g) + ":" + String(g && g.refusal);
  await i("pdf_edit", { op: { op: "replaceText", page: 0, run: g.index, text: "Привет Ωμέγα" } });
  const words = (await i("pdf_text", { page: 0 })).words.map((w) => w.t).join(" ");
  r.swapped = String(words.includes("Привет Ωμέγα"));
  r.again = (await i("pdf_text_runs", { page: 0 })).find((x) => x.index === g.index).text;
  r.missing = await err(() => i("pdf_edit", { op: { op: "replaceText", page: 0, run: g.index, text: "Ωz" } }));
  const locked = runs.find((x) => x.refusal === "fontNotEmbedded" && x.text.length > 0);
  r.locked = locked ? await err(() => i("pdf_edit", { op: { op: "replaceText", page: 0, run: locked.index, text: "x" } })) : "sem trecho";
  const [x0, y0, x1, y1] = locked.rect;
  await i("pdf_edit", { op: { op: "cover", page: 0, rect: { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }, color: locked.background } });
  await i("pdf_edit", { op: { op: "addText", page: 0, at: locked.at, text: "Novo", size: locked.size, color: locked.color } });
  r.over = String((await i("pdf_meta")).edit.canUndo && (await i("pdf_text", { page: 0 })).words.length > runs.length);"#,
    )?;
    expect_all(
        &reply,
        "troca de texto",
        &[
            r#"\"found\":\"true:null\""#,
            r#"\"swapped\":\"true\""#,
            r#"\"again\":\"Привет Ωμέγα\""#,
            r#"\"missing\":\"charset\""#,
            r#"\"locked\":\"textLocked\""#,
            r#"\"over\":\"true\""#,
        ],
    )?;
    println!(
        "SELFTEST ok   pdf: troca de texto na mesma fonte; recusa e cobrir com texto por cima"
    );
    let window = app.get_webview_window(&label).ok_or("pdf: janela sumiu")?;
    window.destroy().map_err(|e| e.to_string())?;
    wait_for("janela do texto fechar", Duration::from_secs(10), || {
        labels().is_empty()
    })?;

    // Páginas (spec 37, tarefa 8): girar, duplicar, mover, excluir, em
    // branco, inserir de outro PDF, extrair e salvar com a reescrita.
    let sample =
        papeo_pdf::Document::open(crate::pdf_worker::sample_pdf()).map_err(|e| e.to_string())?;
    let three = papeo_pdf::edit::merge(&[
        papeo_pdf::Document::open(crate::pdf_worker::sample_pdf()).map_err(|e| e.to_string())?,
        papeo_pdf::Document::open(crate::pdf_worker::sample_pdf()).map_err(|e| e.to_string())?,
        sample,
    ])
    .map_err(|e| e.to_string())?;
    let paginas = dir.join("paginas.pdf");
    std::fs::write(&paginas, three).map_err(|e| e.to_string())?;
    let extraido = dir.join("extraido.pdf");
    let salvo = dir.join("paginas-salvo.pdf");
    let _ = std::fs::remove_file(&extraido);
    let _ = std::fs::remove_file(&salvo);
    *lock(&crate::pdf::PICK_TARGETS) = Some(vec![texto.clone()]);
    *lock(&crate::pdf::SAVE_AS_TARGET) = Some(extraido.clone());
    let label = open(&paginas)?;
    let reply = script(
        &label,
        "m",
        r#"const n = (e) => e.pages.length;
  r.start = String((await i("pdf_meta")).pages.length);
  let e = await i("pdf_edit", { op: { op: "rotatePages", pages: [0], quarters: 1 } });
  r.rot = e.pages[0].w + "x" + e.pages[0].h;
  e = await i("pdf_edit", { op: { op: "duplicatePages", pages: [1] } }); r.dup = String(n(e));
  e = await i("pdf_edit", { op: { op: "movePages", pages: [3], to: 0 } }); r.move = String(n(e));
  e = await i("pdf_edit", { op: { op: "deletePages", pages: [0] } }); r.del = String(n(e));
  r.all = await err(() => i("pdf_edit", { op: { op: "deletePages", pages: [0, 1, 2] } }));
  e = await i("pdf_edit", { op: { op: "insertBlank", at: 3, width: 100, height: 150 } }); r.blank = n(e) + ":" + e.pages[3].w;
  e = await i("pdf_insert_from", { at: 0 }); r.from = String(n(e));
  r.words = (await i("pdf_text", { page: 0 })).words.map((w) => w.t).includes("Ωμέγα") ? "ok" : "sem texto";
  r.ext = String(!!(await i("pdf_extract", { pages: [0, 1] })));"#,
    )?;
    expect_all(
        &reply,
        "páginas",
        &[
            r#"\"start\":\"3\""#,
            r#"\"rot\":\"300x200\""#,
            r#"\"dup\":\"4\""#,
            r#"\"move\":\"4\""#,
            r#"\"del\":\"3\""#,
            r#"\"all\":\"badEdit\""#,
            r#"\"blank\":\"4:100\""#,
            r#"\"from\":\"5\""#,
            r#"\"words\":\"ok\""#,
            r#"\"ext\":\"true\""#,
        ],
    )?;
    *lock(&crate::pdf::SAVE_AS_TARGET) = Some(salvo.clone());
    let reply = script(
        &label,
        "m2",
        r#"const e = await i("pdf_undo"); r.undo = String(e.pages.length);
  const s = await i("pdf_save_as", {}); r.saved = s.edit.pages.length + ":" + s.edit.modified;"#,
    )?;
    expect_all(
        &reply,
        "páginas salvas",
        &[r#"\"undo\":\"4\""#, r#"\"saved\":\"4:false\""#],
    )?;
    let count = |p: &std::path::Path| -> Result<usize, String> {
        let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
        Ok(papeo_pdf::Document::open(bytes)
            .map_err(|e| e.to_string())?
            .page_count())
    };
    if count(&extraido)? != 2 || count(&salvo)? != 4 {
        return Err("pdf: páginas extraídas ou salvas com contagem errada".into());
    }
    println!("SELFTEST ok   pdf: páginas giradas, duplicadas, movidas, excluídas, inseridas, extraídas e salvas");
    let window = app.get_webview_window(&label).ok_or("pdf: janela sumiu")?;
    window.destroy().map_err(|e| e.to_string())?;
    wait_for(
        "janela das páginas fechar",
        Duration::from_secs(10),
        || labels().is_empty(),
    )?;

    // Juntar PDFs (R26): janela nova, sem arquivo e marcada como não salva.
    crate::pdf::merge_files(app, &[paginas.clone(), texto.clone()])?;
    let mut label = String::new();
    wait_for("janela dos PDFs juntados", Duration::from_secs(20), || {
        label = labels().into_iter().next().unwrap_or_default();
        !label.is_empty()
    })?;
    let reply = script(
        &label,
        "n",
        r#"const m = await i("pdf_meta"); r.merged = m.pages.length + ":" + m.edit.modified + ":" + m.path + ":" + m.title;
  r.save = await err(() => i("pdf_save", {}));"#,
    )?;
    // O título segue o idioma do sistema (o CI roda em inglês).
    let merged = format!(
        r#"\"merged\":\"4:true:null:{}.pdf\""#,
        papeo_core::i18n::tr("PDFs juntados")
    );
    expect_all(
        &reply,
        "juntar",
        &[merged.as_str(), r#"\"save\":\"needsSaveAs\""#],
    )?;
    if !crate::pdf::modified_labels().contains(&label) {
        return Err("pdf: PDFs juntados não aparecem como não salvos".into());
    }
    println!("SELFTEST ok   pdf: juntar PDFs abre janela nova ainda não salva");
    let window = app.get_webview_window(&label).ok_or("pdf: janela sumiu")?;
    window.destroy().map_err(|e| e.to_string())?;
    wait_for(
        "janela dos PDFs juntados fechar",
        Duration::from_secs(10),
        || labels().is_empty(),
    )?;

    // PDF com senha (spec 46): nada do documento antes da senha; a errada é
    // recusada; o `/P` vale até a senha de dono; o trabalhador refeito
    // depois de uma queda usa a senha guardada na memória.
    let protected = dir.join("protegido.pdf");
    std::fs::write(&protected, crate::pdf_worker::protected_pdf()).map_err(|e| e.to_string())?;
    let label = open(&protected)?;
    let page = format!("/{label}/0/1.png");
    if crate::pdf::serve(&label, &page).status() == 200 {
        return Err("pdf com senha: página servida antes da senha".into());
    }
    let reply = script(
        &label,
        "senha1",
        r#"r.locked = String((await i("pdf_meta")).locked);
  r.wrong = await err(() => i("pdf_unlock", { password: "errada" }));
  await i("pdf_unlock", { password: "abrir" });
  const m = await i("pdf_meta"); const p = m.protection;
  r.after = m.locked + ":" + m.pages.length + ":" + p.algorithm + ":" + p.owner + ":" + p.permissions.print + ":" + p.permissions.modify;
  r.perm = await err(() => i("pdf_edit", { op: c(0, 10) }));
  r.notOwner = await err(() => i("pdf_unlock_owner", { password: "abrir" }));
  await i("pdf_unlock_owner", { password: "dono" });
  r.edit = String((await i("pdf_edit", { op: c(0, 10) })).modified);"#,
    )?;
    expect_all(
        &reply,
        "PDF com senha",
        &[
            r#"\"locked\":\"true\""#,
            r#"\"wrong\":\"wrongPassword\""#,
            r#"\"after\":\"false:1:aes-256:false:true:false\""#,
            r#"\"perm\":\"permModify\""#,
            r#"\"notOwner\":\"notOwner\""#,
            r#"\"edit\":\"true\""#,
        ],
    )?;
    if crate::pdf::serve(&label, &page).status() != 200 {
        return Err("pdf com senha: página não veio depois da senha".into());
    }
    let old = crate::pdf::worker_pid(&label).ok_or("pdf com senha: sem trabalhador")?;
    if !alive(old, true) {
        return Err("pdf com senha: não consegui derrubar o trabalhador".into());
    }
    wait_for("trabalhador cair", Duration::from_secs(10), || {
        !alive(old, false)
    })?;
    let reply = script(
        &label,
        "senha2",
        r#"const e = await i("pdf_edit", { op: c(0, 80) }); r.respawn = e.modified + ":" + e.canUndo;"#,
    )?;
    expect_all(
        &reply,
        "PDF com senha refeito",
        &[r#"\"respawn\":\"true:true\""#],
    )?;
    if let Some(w) = crate::pdf::windows(app)
        .into_iter()
        .find(|w| w.label() == label)
    {
        let _ = w.destroy();
    }
    wait_for(
        "janela do PDF com senha fechar",
        Duration::from_secs(10),
        || !labels().contains(&label),
    )?;
    println!(
        "SELFTEST ok   pdf: senha de abertura, permissões, senha de dono e trabalhador refeito"
    );

    // Queda do trabalhador: a janela é avisada e o pedido seguinte falha.
    let label = open(&crash)?;
    let pid = crate::pdf::worker_pid(&label).ok_or("pdf: janela sem trabalhador")?;
    if !alive(pid, true) {
        return Err("pdf: não consegui derrubar o trabalhador".into());
    }
    let path = format!("/{label}/0/1.png");
    let reply = crate::pdf::serve(&label, &path);
    if reply.status() != 500 || reply.body() != b"crashed" {
        return Err(format!("pdf: depois da queda: {}", reply.status()));
    }
    wait_for("aviso de queda", Duration::from_secs(5), || {
        lock(&failures).iter().any(|p| p.contains("crashed"))
    })?;
    if crate::pdf::serve(&label, &path).status() != 500 {
        return Err("pdf: pedido depois da queda não falhou".into());
    }
    println!("SELFTEST ok   pdf: queda do trabalhador avisa a janela");

    app.unlisten(listener);
    app.unlisten(failed_listener);
    for w in crate::pdf::windows(app) {
        let _ = w.destroy();
    }
    wait_for("janelas do PDF fecharem", Duration::from_secs(10), || {
        labels().is_empty()
    })
}

/// "Abrir com" (spec 35 R28) pelo mesmo caminho da segunda execução e do
/// `Opened` do macOS: abre a planilha; o mesmo arquivo de novo não cria
/// outra janela; com o app bloqueado o pedido espera e abre no desbloqueio.
fn open_with_case(app: &AppHandle) -> Result<(), String> {
    let dir = base_dir().join("abrir-com");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let first = dir.join("vendas.csv");
    let second = dir.join("estoque.csv");
    std::fs::write(&first, "produto;qtd\nCaneta;3\n").map_err(|e| e.to_string())?;
    std::fs::write(&second, "item;saldo\nPapel;10\n").map_err(|e| e.to_string())?;
    let count = || crate::sheets::windows(app).len();
    let before = count();
    let args = |p: &std::path::Path| {
        vec![
            "papeo.exe".to_string(),
            "--hidden".to_string(),
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ]
    };

    let files = crate::sheets::files_in_args(&args(&first), &dir);
    crate::sheets::open_requested(app, files.clone());
    wait_for("planilha pedida abrir", Duration::from_secs(20), || {
        count() == before + 1
    })?;
    crate::sheets::open_requested(app, files);
    std::thread::sleep(Duration::from_secs(2));
    if count() != before + 1 {
        return Err("abrir com: o mesmo arquivo abriu outra janela".into());
    }
    println!("SELFTEST ok   abrir com: arquivo pedido abre uma vez");

    let set_locked = |locked: bool| {
        app.state::<AppState>().lock().locked = locked;
        crate::webviews::apply_layout(app);
    };
    set_locked(true);
    crate::sheets::open_requested(app, crate::sheets::files_in_args(&args(&second), &dir));
    std::thread::sleep(Duration::from_secs(2));
    if count() != before + 1 {
        set_locked(false);
        return Err("abrir com: abriu com o app bloqueado".into());
    }
    set_locked(false);
    wait_for(
        "pedido abrir no desbloqueio",
        Duration::from_secs(20),
        || count() == before + 2,
    )?;
    println!("SELFTEST ok   abrir com: pedido no bloqueio abre depois");

    // PDF pelo mesmo caminho (spec 36 R10, R13): o pedido despacha pela
    // extensão, espera o desbloqueio e o arquivo entra nos recentes (R11).
    let pdf = dir.join("relatorio.pdf");
    std::fs::write(&pdf, crate::pdf_worker::sample_pdf()).map_err(|e| e.to_string())?;
    let pdfs = || crate::pdf::windows(app).len();
    let pdf_before = pdfs();
    set_locked(true);
    crate::sheets::open_requested(app, crate::sheets::files_in_args(&args(&pdf), &dir));
    std::thread::sleep(Duration::from_secs(2));
    if pdfs() != pdf_before {
        set_locked(false);
        return Err("abrir com: PDF abriu com o app bloqueado".into());
    }
    set_locked(false);
    wait_for(
        "PDF pedido abrir no desbloqueio",
        Duration::from_secs(20),
        || pdfs() == pdf_before + 1,
    )?;
    // Os recentes são gravados logo depois de a janela existir: espera.
    let listed = || {
        tauri::async_runtime::block_on(crate::docs::docs_recent(app.clone()))
            .ok()
            .and_then(|r| serde_json::to_value(&r).ok())
            .and_then(|v| v.as_array().cloned())
            .is_some_and(|items| {
                items
                    .iter()
                    .any(|d| d["kind"] == "pdf" && d["name"] == "relatorio.pdf")
            })
    };
    wait_for("PDF nos recentes", Duration::from_secs(10), listed)
        .map_err(|e| format!("abrir com: o PDF não entrou nos recentes ({e})"))?;
    println!("SELFTEST ok   abrir com: PDF pedido abre no leitor e entra nos recentes");
    for w in crate::pdf::windows(app) {
        let _ = w.destroy();
    }
    wait_for("leitor fechar", Duration::from_secs(10), || {
        pdfs() == pdf_before
    })?;

    for w in crate::sheets::windows(app) {
        let _ = w.destroy();
    }
    wait_for("planilhas fecharem", Duration::from_secs(10), || {
        count() == before
    })?;
    Ok(())
}

/// Anexo com "Visualizar antes": abre na janela, salva e limpa.
fn attachment_case(app: &AppHandle, id: &str) -> Result<(), String> {
    let downloads = base_dir().join("downloads");
    std::fs::create_dir_all(&downloads).map_err(|e| e.to_string())?;
    app.state::<AppState>().update(|inner| {
        let s = &mut inner.config.settings;
        s.attachments = papeo_core::AttachmentMode::Preview;
        s.downloads_dir = Some(downloads.to_string_lossy().into_owned());
        Ok(())
    })?;
    eval(app, id, "runCase('attachment')")?;
    let mut seen = None;
    wait_for("anexo abrir na janela", Duration::from_secs(20), || {
        seen = crate::attachment::inspect(app);
        seen.as_ref()
            .is_some_and(|(_, temp, shown)| *shown && temp.is_file())
    })
    .map_err(|e| format!("{e} (visto: {seen:?}, pedidos: {:?})", lock(&REQUESTS)))?;
    let (name, temp, _) = seen.unwrap_or_default();
    if name != "anexo.pdf" {
        return Err(format!("anexo: nome {name:?}"));
    }
    let saved = || downloads.join("anexo.pdf").is_file();
    if saved() || !crate::state::snapshot(app).downloads.is_empty() {
        return Err("anexo: foi para os downloads antes de salvar".into());
    }
    println!("SELFTEST ok   anexo abriu na visualização");
    tauri::async_runtime::block_on(crate::attachment::attachment_save(app.clone()))?;
    if !saved() || crate::state::snapshot(app).downloads.len() != 1 {
        return Err("anexo: salvar não copiou para os downloads".into());
    }
    tauri::async_runtime::block_on(crate::attachment::attachment_close(app.clone()));
    wait_for("janela do anexo fechar", Duration::from_secs(10), || {
        app.get_window(crate::attachment::ATTACHMENT).is_none()
    })?;
    if temp.exists() {
        return Err("anexo: o arquivo temporário ficou depois de fechar".into());
    }
    println!("SELFTEST ok   anexo salvo e temporário apagado");
    attachment_pdf_case(app, id, &downloads)?;
    #[cfg(not(windows))]
    recovery_case(app, id)?;
    Ok(())
}

/// Anexo PDF no leitor do Papeo (spec 36 R12): "Abrir no leitor" fecha a
/// visualização e abre o leitor; "Salvar uma cópia" grava os bytes do anexo
/// (não há arquivo no disco) com a marca de arquivo vindo da internet.
fn attachment_pdf_case(
    app: &AppHandle,
    id: &str,
    downloads: &std::path::Path,
) -> Result<(), String> {
    // O download pela página já foi conferido; aqui o anexo entra pelo
    // caminho do e-mail (a mesma visualização), sem depender do navegador
    // aceitar um segundo download automático.
    if !crate::attachment::show_bytes(app, id, "anexo.pdf", ATTACHMENT_PDF.as_bytes())? {
        return Err("anexo no leitor: PDF sem visualização".into());
    }
    wait_for("anexo abrir de novo", Duration::from_secs(20), || {
        crate::attachment::inspect(app).is_some_and(|(_, temp, shown)| shown && temp.is_file())
    })?;
    let labels = || -> Vec<String> {
        crate::pdf::windows(app)
            .iter()
            .map(|w| w.label().to_string())
            .collect()
    };
    let old = labels();
    let before = old.len();
    tauri::async_runtime::block_on(crate::attachment::attachment_pdf(app.clone()))
        .map_err(|e| format!("anexo no leitor: {e}"))?;
    wait_for("leitor do anexo abrir", Duration::from_secs(20), || {
        crate::pdf::windows(app).len() == before + 1
            && app.get_window(crate::attachment::ATTACHMENT).is_none()
    })?;
    let label = labels()
        .into_iter()
        .find(|l| !old.contains(l))
        .ok_or("anexo no leitor: janela sumiu")?;
    let webview = app
        .get_webview(&label)
        .ok_or("anexo no leitor: webview sumiu")?;
    let target = downloads.join("leitor-copia.pdf");
    let _ = std::fs::remove_file(&target);
    *lock(&crate::pdf::SAVE_TARGET) = Some(target.clone());
    let saved = tauri::async_runtime::block_on(crate::pdf::pdf_save_copy(webview))
        .map_err(|e| format!("anexo no leitor: salvar cópia: {e}"))?;
    if saved.is_none() || std::fs::read(&target).ok().as_deref() != Some(ATTACHMENT_PDF.as_bytes())
    {
        return Err(format!("anexo no leitor: cópia errada ({saved:?})"));
    }
    #[cfg(windows)]
    {
        let zone = format!("{}:Zone.Identifier", target.display());
        if !std::fs::read_to_string(&zone).is_ok_and(|z| z.contains("ZoneId=3")) {
            return Err("anexo no leitor: cópia sem a marca de internet".into());
        }
    }
    println!("SELFTEST ok   anexo PDF abre no leitor; cópia salva com a marca de internet");
    // "Esqueci o PIN" fecha o leitor do anexo (só os de anexo).
    crate::pdf::close_attachments(app);
    wait_for("leitor do anexo fechar", Duration::from_secs(10), || {
        crate::pdf::windows(app).len() == before
    })?;
    // O mesmo para a planilha aberta de um anexo ("Editar no Papeo").
    let sheets = crate::sheets::windows(app).len();
    crate::sheets::open_attachment(app, papeo_office::blank_xlsx("Plan1"), "anexo.xlsx")
        .map_err(|e| format!("planilha do anexo: {e}"))?;
    wait_for("planilha do anexo abrir", Duration::from_secs(20), || {
        crate::sheets::windows(app).len() == sheets + 1
    })?;
    crate::sheets::close_attachments(app);
    wait_for("planilha do anexo fechar", Duration::from_secs(10), || {
        crate::sheets::windows(app).len() == sheets
    })?;
    println!("SELFTEST ok   \"Esqueci o PIN\" fecha o leitor e a planilha de anexos");
    Ok(())
}

/// "Esqueci o PIN" no app de verdade, com dados sintéticos na pasta
/// temporária: uma falha ao apagar mantém o app bloqueado com o PIN e as
/// integrações; a recuperação completa apaga a fila inteira (inclusive de
/// conta que não existe mais, ilegível ou pela metade), o cofre, os
/// endereços e as listas, cancela o envio em espera e nada volta a ser
/// gravado depois. Só macOS/Linux: o cofre do Windows é o do sistema, e o
/// autoteste não mexe nele.
#[cfg(not(windows))]
fn recovery_case(app: &AppHandle, id: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let base = base_dir();
    crate::secrets::init(app, &base);
    crate::mail::init(app);
    crate::mailbox::init(app);
    crate::address_book::init(app, base.join("mail-contacts.json"));
    crate::mail_rules::init(app, base.join("mail-rules.json"));
    crate::outbox::init(app, &base);
    crate::mail_cache::init_test(app, base.join("mail-cache"));
    crate::mail_offline::init_test(app, base.join("mail-offline"));
    crate::talk::init(app);
    // Conta de e-mail sintética (porta fechada: nenhum servidor responde).
    let user = "autoteste@exemplo.invalid";
    let account = papeo_core::mail::MailAccount {
        host: "127.0.0.1".into(),
        port: 9,
        user: user.into(),
        sleep_site: false,
        starttls: false,
        whole_inbox: false,
        auth: papeo_core::mail::MailAuth::Password,
        signature: String::new(),
        signature_html: "".into(),
        aliases: Vec::new(),
        rules: Vec::new(),
    };
    app.state::<AppState>().update(|inner| {
        inner.service_mut(id)?.mail = Some(account.clone());
        inner.config.settings.mail_undo_secs = 5;
        inner.config.lock_pin = Some(papeo_core::LockPin::new("2468")?);
        inner.config.settings.lock.enabled = true;
        Ok(())
    })?;
    crate::secrets::write(
        app,
        id,
        &crate::secrets::Saved {
            host: account.host.clone(),
            port: account.port,
            user: user.into(),
            secret: "senha-sintetica".into(),
        },
    )?;
    let outbox = base.join("outbox");
    let hex = |c: char| std::iter::repeat_n(c, 24).collect::<String>();
    let held = |account: &str| {
        format!(
            r#"{{"account":"{account}","draft":{{"to":["a@exemplo.invalid"],"subject":"s","body":"b"}},"created":{}}}"#,
            crate::state::now_secs()
        )
    };
    let write = |p: PathBuf, body: &str| std::fs::write(p, body).map_err(|e| e.to_string());
    std::fs::create_dir_all(&outbox).map_err(|e| e.to_string())?;
    write(outbox.join(format!("{}.json", hex('a'))), &held(id))?;
    write(
        outbox.join(format!("{}.json", hex('b'))),
        &held("svc-removida"),
    )?;
    write(outbox.join(format!("{}.json", hex('c'))), "{")?;
    write(outbox.join("x.tmp-papeo"), "pela metade")?;
    std::fs::create_dir_all(base.join("mail-cache")).map_err(|e| e.to_string())?;
    write(base.join("mail-cache").join(format!("{id}.json")), "{}")?;
    // E-mail guardado para ler sem rede (spec 42, R17).
    std::fs::create_dir_all(base.join("mail-offline").join(id)).map_err(|e| e.to_string())?;
    write(base.join("mail-offline").join(id).join("index.bin"), "{}")?;
    write(base.join("mail-contacts.json"), "{}")?;
    write(base.join("mail-rules.json"), "{}")?;
    // Envio na espera (5 s) quando a recuperação acontece.
    let draft: crate::mailbox::Draft = serde_json::from_value(serde_json::json!({
        "to": ["a@exemplo.invalid"], "subject": "em espera", "body": "oi", "attachments": []
    }))
    .map_err(|e| e.to_string())?;
    let hold = crate::outbox::hold(app, id.to_owned(), draft)?;
    let held_file = outbox.join(format!("{}.json", hold.hold_id));
    if !held_file.is_file() {
        return Err("recuperação: o envio em espera não foi guardado".into());
    }
    crate::lock::lock_app(app);
    if !app.state::<AppState>().lock().locked {
        return Err("recuperação: o app não bloqueou".into());
    }

    // Falha local (a pasta da fila não deixa apagar): continua bloqueado,
    // com o PIN e o IMAP; nada é dado como recuperado.
    let perms = |mode| {
        std::fs::set_permissions(&outbox, std::fs::Permissions::from_mode(mode))
            .map_err(|e| e.to_string())
    };
    perms(0o500)?;
    let failed = tauri::async_runtime::block_on(crate::lock::forget_pin(app));
    perms(0o700)?;
    {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let mail_kept = inner.service(id).is_ok_and(|s| s.mail.is_some());
        if failed.is_ok() || !inner.locked || inner.config.lock_pin.is_none() || !mail_kept {
            return Err(format!(
                "recuperação com falha: resultado {failed:?}, bloqueado {}, PIN {}, IMAP {mail_kept}",
                inner.locked,
                inner.config.lock_pin.is_some()
            ));
        }
    }
    println!("SELFTEST ok   falha ao apagar mantém o app bloqueado com o PIN");

    tauri::async_runtime::block_on(crate::lock::forget_pin(app))?;
    let check = |when: &str| -> Result<(), String> {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.locked || inner.config.lock_pin.is_some() {
            return Err(format!("recuperação ({when}): app bloqueado ou com PIN"));
        }
        if inner
            .config
            .services
            .iter()
            .any(|s| s.mail.is_some() || s.talk.is_some())
        {
            return Err(format!(
                "recuperação ({when}): IMAP/Talk ficaram na configuração"
            ));
        }
        drop(inner);
        let left: Vec<_> = std::fs::read_dir(&outbox)
            .map(|l| l.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_default();
        if !left.is_empty() {
            return Err(format!("recuperação ({when}): fila ficou com {left:?}"));
        }
        for gone in [
            "mail-secrets.json",
            "mail-contacts.json",
            "mail-rules.json",
            "mail-cache",
            "mail-offline",
        ] {
            if base.join(gone).exists() {
                return Err(format!("recuperação ({when}): {gone} ficou"));
            }
        }
        let disk = std::fs::read_to_string(base.join("services.json")).unwrap_or_default();
        if disk.contains(user) || disk.contains("argon2id") {
            return Err(format!(
                "recuperação ({when}): services.json guarda IMAP ou PIN"
            ));
        }
        Ok(())
    };
    check("logo depois")?;
    // A espera do envio termina depois da limpeza: não envia nem regrava.
    std::thread::sleep(Duration::from_secs(7));
    check("depois da espera do envio")?;
    println!("SELFTEST ok   recuperação apaga a fila inteira e nada é regravado");
    Ok(())
}

/// Porta do SMTP falso; o app a usa no lugar da 465 (`mailbox::smtp_of`).
static SMTP_PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

pub fn smtp_port() -> Option<u16> {
    SMTP_PORT.get().copied()
}

/// SMTP falso em `localhost`, numa porta livre (o macOS não deixa escutar na
/// 465 sem root). Só no IPv4: onde `localhost` resolve primeiro para `::1`,
/// o app precisa tentar os outros endereços ao ver se há rede
/// (`scheduled::online`) e ao enviar.
struct SmtpBed(Vec<crate::fake_smtp::FakeSmtp>);

impl SmtpBed {
    fn start(tls: &std::sync::Arc<rustls::ServerConfig>) -> Result<Self, String> {
        use crate::fake_smtp::{Fail, FakeSmtp};
        use std::net::Ipv4Addr;
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        let port = v4.local_addr().map_err(|e| e.to_string())?.port();
        // Algo já escutando em `[::1]` na mesma porta receberia o envio antes
        // do falso. Livre (ou sem IPv6), fica fechada e o app passa ao IPv4.
        match TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, port)) {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                return Err(format!(
                    "e-mail: [::1]:{port} já está em uso por outro programa"
                ));
            }
            _ => {}
        }
        if SMTP_PORT.set(port).is_err() {
            return Err("e-mail: SMTP falso iniciado duas vezes".into());
        }
        let servers = [v4]
            .into_iter()
            .map(|listener| {
                let tls = tls.clone();
                FakeSmtp::start_with(listener, Fail::Nothing, move |s| tls_accept(&tls, s))
            })
            .collect();
        Ok(Self(servers))
    }

    /// Corpos recebidos no `DATA`, em texto.
    fn received(&self) -> Vec<String> {
        self.0
            .iter()
            .flat_map(|s| {
                s.state()
                    .received
                    .iter()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn set_fail(&self, fail: crate::fake_smtp::Fail) {
        for s in &self.0 {
            s.set_fail(fail);
        }
    }
}

/// Conta de e-mail de teste com os servidores falsos (IMAP e SMTP em TLS).
struct MailBed {
    id: String,
    imap: papeo_core::fake_imap::FakeImap,
    smtp: SmtpBed,
}

/// E-mail mínimo (RFC 5322).
fn raw_mail(n: u32, subject: &str, body: &str) -> Vec<u8> {
    format!(
        "From: remetente{n}@exemplo.invalid\r\nTo: autoteste@exemplo.invalid\r\n\
         Subject: {subject}\r\nDate: Tue, 1 Dec 2026 10:00:00 +0000\r\n\
         Message-ID: <autoteste-{n}@exemplo.invalid>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// Sobe os servidores falsos e cria a conta de teste, num serviço só dela.
/// O estado do e-mail que o app normalmente cria no `setup` (cofre, filas,
/// leitores) entra aqui, só se ainda não existe (no macOS o `recovery_case`
/// já criou o dele, e `manage` repetido seria ignorado); os vigias de rede
/// (`mail::init`) não sobem, e os casos chamam o código do app direto.
fn mail_bed(app: &AppHandle) -> Result<MailBed, String> {
    use papeo_core::fake_imap::{FakeFolder, FakeImap};
    let base = base_dir();
    if app.try_state::<crate::secrets::SecretStore>().is_none() {
        crate::secrets::init_test(app);
    }
    if app.try_state::<crate::mailbox::MailReaders>().is_none() {
        crate::mailbox::init(app);
    }
    if app.try_state::<crate::mail_cache::MailCaches>().is_none() {
        crate::mail_cache::init_test(app, base.join("mail-cache"));
    }
    if app
        .try_state::<crate::address_book::MailContacts>()
        .is_none()
    {
        crate::address_book::init(app, base.join("mail-contacts.json"));
    }
    if app.try_state::<crate::mail_rules::RuleState>().is_none() {
        crate::mail_rules::init(app, base.join("mail-rules.json"));
    }
    if app.try_state::<crate::outbox::Outbox>().is_none() {
        crate::outbox::init_test(app, &base);
    }
    if app.try_state::<crate::scheduled::Scheduled>().is_none() {
        crate::scheduled::init_test(app, &base);
    }
    if app
        .try_state::<crate::mail_offline::OfflineStore>()
        .is_none()
    {
        crate::mail_offline::init_test(app, base.join("mail-offline"));
    }

    let tls = tls_server()?;
    let mut inbox = FakeFolder::new("INBOX", 11);
    inbox.add(raw_mail(1, "Ola equipe", "Bom dia a todos"), &["\\Seen"]);
    inbox.add(
        raw_mail(2, "Resumo mensal", "Segue o relatorio de vendas"),
        &[],
    );
    inbox.add(raw_mail(3, "Convite", "Reuniao amanha cedo"), &[]);
    let mut archive = FakeFolder::new("Arquivo", 12);
    archive.add(
        raw_mail(4, "Resumo antigo", "Veja o relatorio de 2025"),
        &[],
    );
    archive.add(raw_mail(5, "Contrato", "Assinado"), &["\\Seen"]);
    let mut sent = FakeFolder::new("Enviados", 13).special("\\Sent");
    sent.add(raw_mail(6, "Re: Resumo", "Enviei o relatorio"), &["\\Seen"]);
    let mut trash = FakeFolder::new("Lixeira", 14).special("\\Trash");
    trash.add(raw_mail(7, "Lixo", "Sem valor"), &[]);
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let imap_tls = tls.clone();
    let imap = FakeImap::start_with(listener, vec![inbox, archive, sent, trash], move |s| {
        tls_accept(&imap_tls, s)
    });
    let smtp = SmtpBed::start(&tls)?;

    let service = papeo_core::Service::new(
        papeo_core::ServiceKind::Email,
        Some("E-mail autoteste".into()),
        Some("http://127.0.0.1:1/".into()),
    )?;
    let id = service.id.clone();
    let user = "autoteste@exemplo.invalid";
    let account = papeo_core::mail::MailAccount {
        host: "localhost".into(),
        port: imap.addr().port(),
        user: user.into(),
        sleep_site: false,
        starttls: false,
        whole_inbox: false,
        auth: papeo_core::mail::MailAuth::Password,
        signature: String::new(),
        signature_html: "".into(),
        aliases: Vec::new(),
        rules: Vec::new(),
    };
    app.state::<AppState>().update(|inner| {
        inner.config.services.push(service);
        inner.service_mut(&id)?.mail = Some(account.clone());
        let s = &mut inner.config.settings;
        s.mail_offline = true;
        s.mail_global_search = true;
        s.mail_undo_secs = 5;
        // O vigia de rede não roda: a conta consta como conectada.
        inner.mail.insert(
            id.clone(),
            crate::state::MailLive {
                status: crate::state::MailStatus::Ok,
                unread: 0,
                generation: 0,
            },
        );
        Ok(())
    })?;
    crate::secrets::write(
        app,
        &id,
        &crate::secrets::Saved {
            host: account.host.clone(),
            port: account.port,
            user: user.into(),
            secret: "senha-autoteste".into(),
        },
    )?;
    Ok(MailBed { id, imap, smtp })
}

fn mail_draft(subject: &str) -> Result<crate::mailbox::Draft, String> {
    serde_json::from_value(serde_json::json!({
        "to": ["destino@exemplo.invalid"],
        "subject": subject,
        "body": "corpo-secreto-do-autoteste",
        "attachments": []
    }))
    .map_err(|e| e.to_string())
}

/// Algum arquivo da pasta tem `needle` em texto (o que a cifra não deixa).
fn dir_leaks(dir: &std::path::Path, needles: &[&str]) -> Result<Option<String>, String> {
    let Ok(list) = std::fs::read_dir(dir) else {
        return Ok(None);
    };
    for entry in list.flatten() {
        let Ok(bytes) = std::fs::read(entry.path()) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        if let Some(n) = needles.iter().find(|n| text.contains(**n)) {
            return Ok(Some(format!(
                "{} tem {n:?} em texto",
                entry.path().display()
            )));
        }
    }
    Ok(None)
}

/// E-mail no app de verdade, contra servidores IMAP e SMTP falsos com TLS:
/// não lidas por pasta (spec 40), busca global (spec 47), adiantamento sem
/// rede sem marcar como lido (specs 42 e 49), desfazer envio (spec 16),
/// envio agendado (spec 41), o editor com imagem, anexo e lembrete (specs
/// 63 a 65), a procura por remetente, o envio por outro endereço, a resposta
/// de convite e as regras (specs 66, 67, 69 e 71).
fn mail_cases(app: &AppHandle) -> Result<(), String> {
    let bed = mail_bed(app)?;
    mail_counts_case(app, &bed)?;
    mail_search_case(app, &bed)?;
    mail_prefetch_case(app, &bed)?;
    mail_undo_case(app, &bed)?;
    mail_scheduled_case(app, &bed)?;
    mail_compose_case(app, &bed)?;
    mail_alias_case(app, &bed)?;
    mail_invitation_case(app, &bed)?;
    mail_rules_case(app, &bed)?;
    mail_folders_case(app, &bed)?;
    auto_backup_case(app)
}

/// Spec 40: não lidas por pasta; Lixeira não conta; a segunda rodada em
/// menos de 30 s pula. Re-checagem L1 do PR #17: uma rodada que caiu não
/// gasta a janela de 30 s.
fn mail_counts_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    bed.imap
        .fail_on("STATUS", papeo_core::fake_imap::Fault::Drop);
    if tauri::async_runtime::block_on(crate::mailbox::folder_counts(app.clone(), bed.id.clone()))
        .is_ok()
    {
        return Err("e-mail (não lidas): a rodada com a conexão caída não falhou".into());
    }
    let folders =
        tauri::async_runtime::block_on(crate::mailbox::folder_counts(app.clone(), bed.id.clone()))?
            .ok_or("e-mail (não lidas): a rodada pulou")?;
    let unseen = |path: &str| folders.iter().find(|f| f.path == path).map(|f| f.unseen);
    let got = [
        unseen("INBOX"),
        unseen("Arquivo"),
        unseen("Enviados"),
        unseen("Lixeira"),
    ];
    let want = [Some(Some(2)), Some(Some(1)), Some(Some(0)), Some(None)];
    if got != want {
        return Err(format!("e-mail (não lidas): {got:?}, esperado {want:?}"));
    }
    let again =
        tauri::async_runtime::block_on(crate::mailbox::folder_counts(app.clone(), bed.id.clone()))?;
    if again.is_some() {
        return Err("e-mail (não lidas): a segunda rodada não esperou os 30 s".into());
    }
    println!("SELFTEST ok   e-mail: não lidas por pasta, Lixeira sem contador (spec 40)");
    Ok(())
}

/// Spec 47: a busca global olha a Caixa de Entrada e os Enviados (não o
/// Arquivo) e nada achado volta vazio.
fn mail_search_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    let readers = app.state::<crate::mailbox::MailReaders>();
    let scope = crate::mailbox::sender_scope(app, &bed.id)?;
    let search = |q: &str| {
        let ticket = readers.search.begin();
        let result = tauri::async_runtime::block_on(crate::mailbox::search_global(
            app.clone(),
            scope.clone(),
            q.into(),
            ticket,
        ));
        readers.search.end(ticket);
        result
    };
    let found = search("relatorio")?;
    let hits: Vec<(&str, String, u32)> = found
        .hits
        .iter()
        .map(|h| (h.role, h.folder.clone(), h.message.uid))
        .collect();
    let want = [
        ("inbox", "INBOX".to_owned(), 2),
        ("sent", "Enviados".to_owned(), 1),
    ];
    if found.state != "ok" || hits != want {
        return Err(format!(
            "e-mail (busca global): estado {}, achados {hits:?}, esperado {want:?}",
            found.state
        ));
    }
    let none = search("palavra-que-nao-existe")?;
    if !none.hits.is_empty() {
        return Err("e-mail (busca global): achou o que não existe".into());
    }
    println!(
        "SELFTEST ok   e-mail: busca global acha na Caixa de Entrada e nos Enviados (spec 47)"
    );
    Ok(())
}

/// Specs 42 e 49: o adiantamento guarda a Caixa de Entrada inteira, sem
/// pedir o corpo de um jeito que marque como lida.
fn mail_prefetch_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    let id = &bed.id;
    let account = app
        .state::<AppState>()
        .lock()
        .service(id)?
        .mail
        .clone()
        .ok_or("e-mail (adiantamento): conta sem IMAP")?;
    let (mut skip, mut saved) = (0, 0);
    for _ in 0..10 {
        let step = tauri::async_runtime::block_on(crate::mailbox::prefetch(
            app.clone(),
            id.clone(),
            skip,
        ))?;
        saved += step.saved;
        match step.next {
            Some(next) => skip = next,
            None => break,
        }
    }
    let index = crate::mail_offline::index(app, id, &account);
    let mut stored: Vec<(String, Vec<u32>)> = index
        .into_iter()
        .map(|s| {
            let mut uids = s.uids;
            uids.sort_unstable();
            (s.folder, uids)
        })
        .collect();
    stored.sort();
    if saved != 3 || stored != [("INBOX".to_owned(), vec![1, 2, 3])] {
        return Err(format!(
            "e-mail (adiantamento): guardou {saved}, guardadas {stored:?}"
        ));
    }
    let usage = crate::mail_offline::usage(app);
    let mine = usage.accounts.iter().find(|u| &u.id == id);
    if !mine.is_some_and(|u| u.messages == 3 && u.bytes > 0) {
        return Err(format!(
            "e-mail (adiantamento): uso {:?}",
            mine.map(|u| (u.messages, u.bytes))
        ));
    }
    // Nenhum `BODY[...]` sem PEEK (marcaria como lida) nem `\Seen` no
    // servidor.
    let fetched = bed.imap.sent("UID FETCH");
    if fetched.is_empty()
        || fetched.iter().any(|c| {
            let upper = c.to_ascii_uppercase();
            upper.matches("BODY[").count() > upper.matches("BODY.PEEK[").count()
        })
    {
        return Err(format!("e-mail (adiantamento): FETCH {fetched:?}"));
    }
    let stores = [bed.imap.sent("UID STORE"), bed.imap.sent("STORE")].concat();
    if stores.iter().any(|c| c.contains("Seen")) {
        return Err(format!("e-mail (adiantamento): STORE {stores:?}"));
    }
    let state = bed.imap.state();
    let seen: Vec<(u32, bool)> = state
        .folder("INBOX")
        .map(|f| {
            f.messages
                .iter()
                .map(|m| (m.uid, m.flags.iter().any(|x| x == "\\Seen")))
                .collect()
        })
        .unwrap_or_default();
    if seen != [(1, true), (2, false), (3, false)] {
        return Err(format!(
            "e-mail (adiantamento): marcas no servidor {seen:?}"
        ));
    }
    drop(state);
    stale_owner_put(app, id, &account)?;
    println!("SELFTEST ok   e-mail: adiantamento guarda 3 mensagens sem marcar como lidas (specs 42 e 49)");
    Ok(())
}

/// Re-checagem L2 do PR #17 (spec 42): uma gravação com a conta capturada
/// antes de trocar o usuário não vale; com a conta de agora, vale.
fn stale_owner_put(
    app: &AppHandle,
    id: &str,
    account: &papeo_core::mail::MailAccount,
) -> Result<(), String> {
    use crate::mail_offline::{get, put, Stored};
    let view = get(app, id, account, "INBOX", 11, 2)
        .ok_or("e-mail (dono): mensagem 2 não está guardada")?;
    let mut stale = account.clone();
    stale.user = "outro-dono@exemplo.invalid".into();
    let old = put(app, id, &stale, "INBOX", 11, &view, None);
    let now = put(app, id, account, "INBOX", 11, &view, None);
    if old != Stored::Failed || now != Stored::Saved {
        return Err(format!(
            "e-mail (dono): conta antiga {old:?}, conta de agora {now:?}"
        ));
    }
    Ok(())
}

/// Spec 16 (R14-R17): o envio espera cifrado no disco, "Desfazer" devolve o
/// e-mail sem enviar, e o que não foi desfeito sai no fim da espera.
fn mail_undo_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    use crate::outbox;
    let id = &bed.id;
    let dir = base_dir().join("outbox");
    let first = "Autoteste desfeito 4471";
    let hold = outbox::hold(app, id.clone(), mail_draft(first)?)?;
    let file = dir.join(format!("{}.json", hold.hold_id));
    let waiting = outbox::waiting(app, id)?;
    if waiting.len() != 1 || waiting[0].hold_id != hold.hold_id || waiting[0].subject != first {
        return Err("e-mail (desfazer): o envio não ficou na espera".into());
    }
    if !file.is_file() {
        return Err("e-mail (desfazer): a espera não foi guardada no disco".into());
    }
    if let Some(leak) = dir_leaks(&dir, &[first, "corpo-secreto"])? {
        return Err(format!("e-mail (desfazer): fila sem cifra: {leak}"));
    }
    let back = outbox::cancel(app, &hold.hold_id)?
        .ok_or("e-mail (desfazer): cancelar não devolveu o e-mail")?;
    if back.subject != first || !outbox::waiting(app, id)?.is_empty() {
        return Err("e-mail (desfazer): o e-mail não voltou ou ficou na espera".into());
    }
    // O arquivo fica até o e-mail chegar ao editor.
    outbox::taken(app, &hold.hold_id)?;
    if file.exists() {
        return Err("e-mail (desfazer): o arquivo ficou depois de voltar ao editor".into());
    }

    let second = "Autoteste enviado 4472";
    let hold = outbox::hold(app, id.clone(), mail_draft(second)?)?;
    let file = dir.join(format!("{}.json", hold.hold_id));
    wait_for(
        "e-mail da espera chegar ao SMTP",
        Duration::from_secs(u64::from(hold.secs) + 20),
        || !bed.smtp.received().is_empty(),
    )?;
    let received = bed.smtp.received();
    if received.len() != 1
        || !received[0].contains(second)
        || received.iter().any(|b| b.contains(first))
    {
        return Err(format!(
            "e-mail (desfazer): o SMTP recebeu {} corpo(s), o desfeito saiu ou o novo não",
            received.len()
        ));
    }
    wait_for(
        "fila limpar depois do envio",
        Duration::from_secs(15),
        || {
            !file.exists()
                && outbox::waiting(app, id).is_ok_and(|w| w.is_empty())
                && outbox::unsent(app, id).is_ok_and(|u| u.is_empty())
        },
    )?;
    println!("SELFTEST ok   e-mail: desfazer cancela sem enviar, a espera é cifrada e o resto sai no fim (spec 16)");
    Ok(())
}

/// Spec 41: o agendado sai na hora (cifrado até lá); sem resposta do SMTP
/// depois do corpo vira "pode ter sido enviado"; recusa no destinatário vira
/// "falhou". O laço de manutenção não roda no autoteste: `tick` faz o papel
/// dele. A hora mínima à frente é de 1 minuto, então este caso espera esse
/// tempo uma vez, com os três agendados em horas seguidas.
fn mail_scheduled_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    use crate::fake_smtp::Fail;
    use crate::scheduled::{self, ScheduledView};
    use papeo_core::mail_schedule::State;
    let id = &bed.id;
    let before = bed.smtp.received().len();
    let t0 = crate::state::now_secs();
    let subjects = ["Agendado A 5501", "Agendado B 5502", "Agendado C 5503"];
    let mut plan = Vec::new();
    for (i, subject) in subjects.iter().enumerate() {
        // 20 s entre eles: o anterior termina (e a falha do SMTP muda)
        // antes da hora do seguinte, mesmo numa máquina lenta.
        let at = t0 + 61 + 20 * i as u64;
        let view = scheduled::schedule(app, id.clone(), mail_draft(subject)?, at)?;
        plan.push((view.sched_id, at));
    }
    let listed = scheduled::list(app, id)?;
    if listed.len() != 3 || listed.iter().any(|v| v.state != State::Waiting) {
        return Err("e-mail (agendado): a lista não tem os 3 esperando".into());
    }
    if let Some(leak) = dir_leaks(
        &base_dir().join("scheduled"),
        &["Agendado", "corpo-secreto"],
    )? {
        return Err(format!("e-mail (agendado): fila sem cifra: {leak}"));
    }
    // Antes da hora nada sai.
    scheduled::tick(app);
    if bed.smtp.received().len() != before {
        return Err("e-mail (agendado): saiu antes da hora".into());
    }

    // Espera a hora do item e roda o laço até ele chegar a `done`.
    let drive = |n: usize, what: &str, done: &dyn Fn(Option<&ScheduledView>) -> bool| {
        let (sched, at) = &plan[n];
        let left = at.saturating_sub(crate::state::now_secs());
        wait_for(what, Duration::from_secs(left + 25), || {
            if crate::state::now_secs() >= *at {
                scheduled::tick(app);
            }
            let list = scheduled::list(app, id).unwrap_or_default();
            done(list.iter().find(|v| &v.sched_id == sched))
        })
    };
    let settled = |v: Option<&ScheduledView>| {
        v.is_some_and(|v| !matches!(v.state, State::Waiting | State::Sending))
    };

    drive(0, "agendado A sair", &|v| v.is_none())?;
    let received = bed.smtp.received();
    if received.len() != before + 1 || !received[before].contains(subjects[0]) {
        return Err("e-mail (agendado): o A não chegou ao SMTP".into());
    }
    println!("SELFTEST ok   e-mail: agendado cifrado sai na hora marcada (spec 41)");

    // Sem resposta depois do corpo: o corpo chegou, mas o servidor não
    // confirmou.
    bed.smtp.set_fail(Fail::AfterData);
    drive(1, "agendado B terminar", &settled)?;
    let b = scheduled::list(app, id)?
        .into_iter()
        .find(|v| v.sched_id == plan[1].0)
        .ok_or("e-mail (agendado): o B sumiu")?;
    if b.state != State::MaybeSent || b.error.is_none() || bed.smtp.received().len() != before + 2 {
        return Err(format!(
            "e-mail (agendado): B ficou {:?} ({:?}), corpos {}",
            b.state,
            b.error,
            bed.smtp.received().len() - before
        ));
    }

    // Destinatário recusado: nada saiu, é falha comum.
    bed.smtp.set_fail(Fail::Rcpt);
    drive(2, "agendado C terminar", &settled)?;
    let c = scheduled::list(app, id)?
        .into_iter()
        .find(|v| v.sched_id == plan[2].0)
        .ok_or("e-mail (agendado): o C sumiu")?;
    if c.state != State::Failed || c.error.is_none() || bed.smtp.received().len() != before + 2 {
        return Err(format!(
            "e-mail (agendado): C ficou {:?} ({:?}), corpos {}",
            c.state,
            c.error,
            bed.smtp.received().len() - before
        ));
    }
    bed.smtp.set_fail(Fail::Nothing);
    let owner = crate::mailbox::sender_scope(app, id)?;
    for (sched, _) in &plan {
        let _ = scheduled::take_draft(app, sched, owner.clone());
    }
    println!("SELFTEST ok   e-mail: dúvida depois do corpo vira \"pode ter sido enviado\" e recusa vira falha (spec 41)");
    Ok(())
}

/// Assunto e nome do anexo do `mail_compose_case`.
const COMPOSE_SUBJECT: &str = "Autoteste editor 6601";
const COMPOSE_FILE: &str = "proposta-6601.txt";

/// O que a pessoa faz na janela do editor: cola uma imagem, solta um
/// arquivo, liga o lembrete de 3 dias e envia. Os eventos são sintéticos: o
/// arrastar do Finder e do Explorer não passa por aqui.
const COMPOSE_JS: &str = r##"(async () => {
  const say = (payload) => window.__TAURI_INTERNALS__.invoke("plugin:event|emit", { event: "papeo-selftest", payload });
  let step = "editor";
  const until = async (what, get) => {
    step = what;
    for (let n = 0; n < 200; n++) {
      const got = get();
      if (got) return got;
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error("tempo esgotado");
  };
  const $ = (q) => document.querySelector(q);
  try {
    const body = await until("editor abrir", () => $(".mail-editor .body"));
    await until("texto inicial", () => body.innerText.includes("corpo-do-editor"));
    const canvas = document.createElement("canvas");
    canvas.width = 40; canvas.height = 20;
    const pen = canvas.getContext("2d");
    pen.fillStyle = "#0969da"; pen.fillRect(0, 0, 40, 20);
    const url = canvas.toDataURL("image/png");
    const bytes = Uint8Array.from(atob(url.split(",")[1]), (c) => c.charCodeAt(0));

    step = "colar a imagem";
    body.focus();
    const range = document.createRange();
    range.selectNodeContents(body); range.collapse(false);
    const sel = getSelection(); sel.removeAllRanges(); sel.addRange(range);
    const clip = new DataTransfer();
    clip.items.add(new File([bytes], "image.png", { type: "image/png" }));
    body.dispatchEvent(new ClipboardEvent("paste", { clipboardData: clip, bubbles: true, cancelable: true }));
    await until("imagem no texto", () => $(".mail-editor .body img[data-img]"));
    if ($(".attachments li")) throw new Error("a imagem colada virou anexo");

    const files = new DataTransfer();
    files.items.add(new File(["conteudo do arquivo 6601"], "@FILE@", { type: "text/plain" }));
    const fire = (type) => {
      const e = new DragEvent(type, { dataTransfer: files, bubbles: true, cancelable: true });
      body.dispatchEvent(e);
      return e;
    };
    step = "arrastar o arquivo";
    fire("dragenter");
    if (!fire("dragover").defaultPrevented) throw new Error("o editor não aceitou o arquivo");
    await until("aviso de soltar", () => $(".drop-here"));
    fire("drop");
    await until("arquivo nos anexos", () => document.querySelectorAll(".attachments li").length === 1);
    if ($(".drop-here")) throw new Error("o aviso de soltar ficou na tela");

    step = "abrir Mais opções";
    $("footer button[aria-expanded]").click();
    const select = await until("lembrete em Mais opções", () => $(".options select"));
    const at = Array.from(select.options).findIndex((o) => /\b3\b/.test(o.textContent));
    if (at < 0) throw new Error("sem a opção de 3 dias");
    select.selectedIndex = at;
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await until("lembrete ligado à vista", () => /\b3\b/.test($(".chosen .option")?.textContent ?? ""));

    const send = await until("botão Enviar", () => $("footer button[type=submit]:not(:disabled)"));
    say("editor ok");
    send.click();
  } catch (e) {
    say("editor erro em " + step + ": " + String(e) + " [" + ($(".error")?.textContent ?? "") + "]");
  }
})()"##;

/// Specs 63 a 65: na janela do editor, imagem colada e arquivo solto saem no
/// e-mail; o lembrete vira pendência, a resposta automática não a conclui e
/// a resposta de uma pessoa conclui.
fn mail_compose_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    use crate::compose_window as editor;
    use papeo_core::communication::{Data, Phase};
    static REPLY: Mutex<Option<String>> = Mutex::new(None);
    let id = &bed.id;
    let scope = crate::mailbox::sender_scope(app, id)?;
    let before = bed.smtp.received().len();
    let known = editor::labels();
    tauri::async_runtime::block_on(editor::mail_compose_window(
        app.clone(),
        id.clone(),
        serde_json::json!({
            "owner": scope,
            "to": "Destino <destino@exemplo.invalid>",
            "subject": COMPOSE_SUBJECT,
            "body": "corpo-do-editor",
        }),
    ))?;
    let label = editor::labels()
        .into_iter()
        .find(|l| !known.contains(l))
        .ok_or("e-mail (editor): a janela não abriu")?;
    // A página pode ainda não ter trocado o `about:blank`: o roteiro só roda
    // uma vez, na página do app.
    let listener = app.listen_any("papeo-selftest", |event| {
        if let Ok(text) = serde_json::from_str::<String>(event.payload()) {
            if text.starts_with("editor ") {
                *lock(&REPLY) = Some(text);
            }
        }
    });
    let js = format!(
        "if (window.__TAURI_INTERNALS__ && !window.__papeoCompose && document.querySelector('.mail-editor .body')) {{ window.__papeoCompose = true; {} }}",
        COMPOSE_JS.replace("@FILE@", COMPOSE_FILE)
    );
    let mut last = Instant::now() - Duration::from_secs(1);
    let done = wait_for("editor de e-mail", Duration::from_secs(90), || {
        if last.elapsed() >= Duration::from_millis(500) && lock(&REPLY).is_none() {
            last = Instant::now();
            let _ = eval(app, &label, &js);
        }
        lock(&REPLY).is_some()
    });
    app.unlisten(listener);
    done?;
    match lock(&REPLY).take() {
        Some(r) if r == "editor ok" => {}
        other => return Err(format!("e-mail (editor): {other:?}")),
    }

    // Sai depois da espera do "Desfazer", e a janela fecha sozinha.
    wait_for(
        "e-mail do editor chegar ao SMTP",
        Duration::from_secs(40),
        || bed.smtp.received().len() > before,
    )?;
    wait_for(
        "janela do editor fechar depois do envio",
        Duration::from_secs(15),
        || !editor::labels().contains(&label),
    )?;
    let received = bed.smtp.received();
    if received.len() != before + 1 {
        return Err(format!(
            "e-mail (editor): saíram {} e-mails",
            received.len() - before
        ));
    }
    let raw = &received[before];
    let message_id = compose_check(raw)?;
    println!("SELFTEST ok   e-mail: imagem colada e arquivo solto na janela do editor chegam ao SMTP (specs 63 e 64)");

    // A pendência nasce depois do envio, ligada à cópia em Enviados.
    let open = || {
        let mut rows = Vec::new();
        crate::communication::automatic(app, &scope, false, |_, board| {
            rows = board.reminders();
            Ok(false)
        })
        .map(|_| rows)
    };
    wait_for("lembrete na central", Duration::from_secs(40), || {
        open().is_ok_and(|r| r.len() == 1)
    })?;
    let row = open()?.remove(0);
    let left = row
        .due
        .unwrap_or_default()
        .saturating_sub(crate::state::now_secs() * 1000);
    let days = 3 * 86_400_000;
    let bare = |s: &str| s.trim_matches(['<', '>']).to_owned();
    if bare(&row.sent.message_id) != bare(&message_id)
        || row.sent.folder != "Enviados"
        || left > days
        || left < days - 600_000
    {
        return Err(format!(
            "e-mail (lembrete): pendência {:?}, prazo em {left} ms, enviado {message_id}",
            row.sent
        ));
    }

    // Uma rodada de procura completa. O laço de manutenção não roda no
    // autoteste: `tick` faz o papel dele.
    let searches = || bed.imap.sent("UID SEARCH OR HEADER IN-REPLY-TO").len();
    let round = |what: &str| {
        let from = searches();
        crate::reminders::new_mail(id);
        // Caixa de Entrada e Arquivo.
        wait_for(what, Duration::from_secs(30), || {
            crate::reminders::tick(app);
            searches() >= from + 2
        })?;
        std::thread::sleep(Duration::from_secs(1));
        Ok::<(), String>(())
    };
    let answer = |n: u32, extra: &str| {
        let mail = String::from_utf8_lossy(&raw_mail(n, "Re: Autoteste editor 6601", "Recebi"))
            .replacen(
                "Subject:",
                &format!("In-Reply-To: <{}>\r\n{extra}Subject:", bare(&message_id)),
                1,
            );
        if let Some(inbox) = bed.imap.state().folder_mut("INBOX") {
            inbox.add(mail, &[]);
        }
    };
    round("procura sem resposta")?;
    if open()?.len() != 1 {
        return Err("e-mail (lembrete): concluído sem resposta".into());
    }
    answer(61, "Auto-Submitted: auto-replied\r\n");
    round("procura com resposta automática")?;
    if open()?.len() != 1 {
        return Err("e-mail (lembrete): a resposta automática concluiu".into());
    }
    answer(62, "");
    crate::reminders::new_mail(id);
    wait_for(
        "resposta concluir o lembrete",
        Duration::from_secs(30),
        || {
            crate::reminders::tick(app);
            open().is_ok_and(|r| r.is_empty())
        },
    )?;
    let rows = tauri::async_runtime::block_on(crate::communication::access(
        app.clone(),
        scope.clone(),
        None,
        false,
    ))?;
    let states: Vec<Phase> = rows
        .iter()
        .filter_map(|r| match &r.data {
            Data::Follow { title, state, .. } if title == COMPOSE_SUBJECT => Some(*state),
            _ => None,
        })
        .collect();
    if states != [Phase::Done] {
        return Err(format!("e-mail (lembrete): na central, {states:?}"));
    }
    if bed.smtp.received().len() != before + 1 {
        return Err("e-mail (lembrete): a procura enviou um e-mail".into());
    }
    println!("SELFTEST ok   e-mail: lembrete espera a resposta de uma pessoa e se conclui com ela (spec 65)");
    Ok(())
}

const ALIAS: &str = "vendas@exemplo.invalid";

/// Specs 66 e 67: a procura por remetente numa pasta, e o envio pelo outro
/// endereço da pessoa. Um endereço fora da lista não envia nada.
fn mail_alias_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    use papeo_core::mailbox::Filter;
    let scope = crate::mailbox::sender_scope(app, &bed.id)?;
    let count = |from: &str| {
        let terms = papeo_core::mail_search::SearchTerms {
            from: from.into(),
            ..Default::default()
        };
        tauri::async_runtime::block_on(crate::mailbox::search_count(
            app.clone(),
            scope.clone(),
            "Arquivo".into(),
            String::new(),
            Filter::All,
            terms,
        ))
    };
    let got = (count("remetente4@")?, count("ninguem@")?);
    if got != (1, 0) {
        return Err(format!("e-mail (filtros): {got:?}, esperado (1, 0)"));
    }
    println!("SELFTEST ok   e-mail: procura por remetente em outra pasta (spec 66)");

    app.state::<AppState>().update(|inner| {
        if let Some(mail) = inner.service_mut(&bed.id)?.mail.as_mut() {
            mail.aliases = vec![ALIAS.into()];
        }
        Ok(())
    })?;
    let before = bed.smtp.received().len();
    let send = |from: &str| -> Result<(), String> {
        let mut draft = mail_draft("Autoteste remetente 6701")?;
        draft.from = Some(from.into());
        // Como a tela: o envio direto exige a conta dona do rascunho.
        draft.owner = Some(scope.clone());
        let draft = crate::mailbox::authorize_draft(app, &bed.id, draft)?;
        tauri::async_runtime::block_on(crate::mailbox::send(app.clone(), bed.id.clone(), draft))
    };
    let refused = send("outro@exemplo.invalid");
    let why = refused.as_ref().err().map(String::as_str).unwrap_or("");
    if !why.contains("outro@exemplo.invalid") || bed.smtp.received().len() != before {
        return Err(format!(
            "e-mail (remetente): endereço que não é da pessoa: {refused:?}"
        ));
    }
    send(ALIAS)?;
    let received = bed.smtp.received();
    let from = received
        .get(before)
        .and_then(|raw| {
            raw.lines()
                .find(|l| l.to_ascii_lowercase().starts_with("from:"))
        })
        .unwrap_or_default();
    if received.len() != before + 1 || !from.contains(ALIAS) {
        return Err(format!("e-mail (remetente): saiu com {from:?}"));
    }
    println!("SELFTEST ok   e-mail: sai pelo outro endereço da pessoa, e só por ele (spec 67)");

    // Spec 70: um `De` forjado com o endereço da pessoa, fora de Enviados,
    // não faz do destinatário alguém conhecido.
    let forged = "From: autoteste@exemplo.invalid\r\nTo: Golpe <golpista70@exemplo.invalid>\r\n\
                  Subject: Forjado 7001\r\nDate: Tue, 1 Dec 2026 11:30:00 +0000\r\n\
                  Message-ID: <forjado-7001@exemplo.invalid>\r\n\r\nOi\r\n";
    if let Some(inbox) = bed.imap.state().folder_mut("INBOX") {
        inbox.add(forged, &[]);
    }
    let page = tauri::async_runtime::block_on(crate::mailbox::list(
        app.clone(),
        scope,
        "INBOX".into(),
        0,
        String::new(),
        crate::mailbox::ListOptions::default(),
    ))?;
    if !page.messages.iter().any(|m| m.subject == "Forjado 7001")
        || !crate::address_book::search(app, &bed.id, "golpista70")
            .0
            .is_empty()
    {
        return Err("e-mail (contatos): o destinatário de um e-mail forjado entrou".into());
    }
    println!("SELFTEST ok   e-mail: remetente forjado não cria contato conhecido (spec 70)");
    Ok(())
}

/// Spec 69: o convite aberto oferece resposta pelo endereço convidado; o
/// clique envia um `REPLY` ao organizador e marca o original.
fn mail_invitation_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    let scope = crate::mailbox::sender_scope(app, &bed.id)?;
    let raw = format!(
        "From: agenda@exemplo.invalid\r\nTo: {ALIAS}\r\nSubject: Convite 6901\r\n\
         Date: Tue, 1 Dec 2026 11:00:00 +0000\r\nMessage-ID: <convite-6901@exemplo.invalid>\r\n\
         Content-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\n\
         BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n\
         UID:evento-6901@exemplo.invalid\r\nSEQUENCE:0\r\nSUMMARY:Planejamento\r\n\
         DTSTART:20270110T120000Z\r\nDTEND:20270110T130000Z\r\n\
         ORGANIZER:mailto:organizador@exemplo.invalid\r\n\
         ATTENDEE;RSVP=TRUE;PARTSTAT=NEEDS-ACTION:mailto:{ALIAS}\r\n\
         END:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    let (uid, validity) = {
        let mut state = bed.imap.state();
        let inbox = state
            .folder_mut("INBOX")
            .ok_or("e-mail (convite): sem Caixa de Entrada")?;
        (inbox.add(raw, &[]), inbox.validity)
    };
    let before = bed.smtp.received().len();
    let open = || {
        tauri::async_runtime::block_on(crate::mailbox::open(
            app.clone(),
            scope.clone(),
            "INBOX".into(),
            uid,
            true,
            None,
            Some(validity),
        ))
        .map(|view| view.invitation.and_then(|i| i.reply))
    };
    match open()? {
        Some(r)
            if r.from == ALIAS
                && r.organizer == "organizador@exemplo.invalid"
                && r.status == "NEEDS-ACTION" => {}
        other => return Err(format!("e-mail (convite): resposta oferecida {other:?}")),
    }
    if bed.smtp.received().len() != before {
        return Err("e-mail (convite): abrir enviou uma resposta".into());
    }
    let notice = tauri::async_runtime::block_on(crate::mailbox::invitation_reply(
        app.clone(),
        scope.clone(),
        "INBOX".into(),
        uid,
        Some(validity),
        papeo_core::invitation::Answer::Accepted,
    ))?;
    let received = bed.smtp.received();
    let sent = received.get(before).map(|raw| {
        raw.replace("\r\n ", "")
            .replace("\r\n\t", "")
            .to_ascii_lowercase()
    });
    let sent = sent.unwrap_or_default();
    let missing: Vec<&str> = [
        "from: vendas@exemplo.invalid",
        "to: organizador@exemplo.invalid",
        "method:reply",
        "uid:evento-6901@exemplo.invalid",
        "partstat=accepted",
    ]
    .into_iter()
    .filter(|w| !sent.contains(w))
    .collect();
    if notice.is_some() || received.len() != before + 1 || !missing.is_empty() {
        return Err(format!(
            "e-mail (convite): aviso {notice:?}, {} enviado(s), faltou {missing:?}",
            received.len() - before
        ));
    }
    let marked = bed
        .imap
        .state()
        .folder("INBOX")
        .and_then(|f| f.message(uid))
        .is_some_and(|m| m.flags.iter().any(|f| f == "\\Answered"));
    if !marked || open()?.map(|r| r.status).as_deref() != Some("ACCEPTED") {
        return Err("e-mail (convite): o original não ficou como respondido".into());
    }
    println!("SELFTEST ok   e-mail: aceitar um convite responde ao organizador pelo endereço convidado (spec 69)");
    Ok(())
}

/// Spec 71: com a regra ligada, só o que chega depois vai para a pasta. O
/// laço de manutenção não roda no autoteste: `tick` faz o papel dele.
fn mail_rules_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    let id = &bed.id;
    let mail = || raw_mail(71, "Boletim 7101", "Novidades");
    let old = {
        let mut state = bed.imap.state();
        let inbox = state
            .folder_mut("INBOX")
            .ok_or("e-mail (regras): sem Caixa de Entrada")?;
        inbox.add(mail(), &[])
    };
    let rules = papeo_core::mail_rules::checked(
        serde_json::from_value(serde_json::json!([
            { "from": "remetente71@", "folder": "Arquivo", "seen": true }
        ]))
        .map_err(|e| e.to_string())?,
    )?;
    app.state::<AppState>().update(|inner| {
        if let Some(mail) = inner.service_mut(id)?.mail.as_mut() {
            mail.rules = rules;
        }
        Ok(())
    })?;
    crate::mail_rules::changed(app, id, true);
    let round = || {
        crate::mail_rules::new_mail(id);
        crate::mail_rules::tick(app);
    };
    let file = base_dir().join("mail-rules.json");
    wait_for("regras marcarem o começo", Duration::from_secs(30), || {
        round();
        std::fs::read_to_string(&file).is_ok_and(|t| t.contains(id.as_str()))
    })?;
    let new = {
        let mut state = bed.imap.state();
        let inbox = state
            .folder_mut("INBOX")
            .ok_or("e-mail (regras): sem Caixa de Entrada")?;
        inbox.add(mail(), &[])
    };
    wait_for("regra mover o e-mail novo", Duration::from_secs(30), || {
        round();
        bed.imap
            .state()
            .folder("INBOX")
            .is_some_and(|f| f.message(new).is_none())
    })?;
    let (kept, moved) = {
        let state = bed.imap.state();
        let kept = state
            .folder("INBOX")
            .is_some_and(|f| f.message(old).is_some());
        let moved: Vec<Vec<String>> = state
            .folder("Arquivo")
            .map(|f| {
                f.messages
                    .iter()
                    .filter(|m| String::from_utf8_lossy(&m.raw).contains("Boletim 7101"))
                    .map(|m| m.flags.clone())
                    .collect()
            })
            .unwrap_or_default();
        (kept, moved)
    };
    if !kept || moved.len() != 1 || !moved[0].iter().any(|f| f == "\\Seen") {
        return Err(format!(
            "e-mail (regras): o antigo ficou: {kept}; no Arquivo: {moved:?}"
        ));
    }
    println!("SELFTEST ok   e-mail: a regra move e marca o que chega depois dela, e o antigo fica (spec 71)");
    Ok(())
}

/// Spec 73: criar, renomear (a regra acompanha), recusar a exclusão com
/// regra, excluir levando as mensagens à Lixeira e esvaziar só o contado.
fn mail_folders_case(app: &AppHandle, bed: &MailBed) -> Result<(), String> {
    use crate::mail_folders as folders;
    use tauri::async_runtime::block_on;
    let scope = crate::mailbox::sender_scope(app, &bed.id)?;
    let wrong = |what: &str| format!("e-mail (pastas): {what}");
    let path = block_on(folders::create(
        app.clone(),
        scope.clone(),
        None,
        "Ações".into(),
    ))?;
    bed.imap
        .state()
        .folder_mut(&path)
        .ok_or_else(|| wrong("a pasta criada não existe no servidor"))?
        .add(raw_mail(73, "Contrato 7301", "Texto"), &[]);
    let rule = |folder: &str| -> Result<(), String> {
        let rules = if folder.is_empty() {
            Vec::new()
        } else {
            papeo_core::mail_rules::checked(
                serde_json::from_value(
                    serde_json::json!([{ "from": "nunca73@", "folder": folder }]),
                )
                .map_err(|e| e.to_string())?,
            )?
        };
        app.state::<AppState>().update(|inner| {
            if let Some(mail) = inner.service_mut(&bed.id)?.mail.as_mut() {
                mail.rules = rules;
            }
            Ok(())
        })
    };
    rule(&path)?;
    let moved = block_on(folders::rename(
        app.clone(),
        scope.clone(),
        path,
        "Papéis".into(),
    ))?;
    let followed = app
        .state::<AppState>()
        .lock()
        .service(&bed.id)?
        .mail
        .as_ref()
        .is_some_and(|m| m.rules.iter().any(|r| r.folder == moved.path));
    if !followed || moved.notice.is_some() {
        return Err(wrong("a regra não acompanhou o nome novo"));
    }
    let delete = || {
        block_on(folders::delete(
            app.clone(),
            scope.clone(),
            moved.path.clone(),
        ))
    };
    if delete().is_ok() {
        return Err(wrong("excluiu uma pasta que é destino de regra"));
    }
    rule("")?;
    delete()?;
    let holds = |folder: &str, text: &str| {
        bed.imap.state().folder(folder).is_some_and(|f| {
            f.messages
                .iter()
                .any(|m| String::from_utf8_lossy(&m.raw).contains(text))
        })
    };
    if bed.imap.state().folder(&moved.path).is_some() || !holds("Lixeira", "Contrato 7301") {
        return Err(wrong("a pasta não saiu ou a mensagem não foi à Lixeira"));
    }
    let empty = |folder: &str, seen| {
        block_on(folders::empty(
            app.clone(),
            scope.clone(),
            folder.into(),
            seen,
        ))
    };
    if empty("INBOX", None).is_ok() {
        return Err(wrong("aceitou esvaziar a Caixa de Entrada"));
    }
    let seen = empty("Lixeira", None)?;
    // Chegou depois da pergunta: fica.
    bed.imap
        .state()
        .folder_mut("Lixeira")
        .ok_or_else(|| wrong("sem Lixeira"))?
        .add(raw_mail(73, "Depois 7302", "Texto"), &[]);
    empty("Lixeira", Some(seen))?;
    if seen.count == 0 || holds("Lixeira", "Contrato 7301") || !holds("Lixeira", "Depois 7302") {
        return Err(wrong("esvaziar não apagou só o que foi contado"));
    }
    println!("SELFTEST ok   e-mail: pasta criada, renomeada com a regra, excluída e Lixeira esvaziada (spec 73)");
    Ok(())
}

/// Spec 76: ligar grava a primeira cópia, que abre como backup; a pasta que
/// some vira erro visível e não é recriada; desligar deixa o arquivo.
fn auto_backup_case(app: &AppHandle) -> Result<(), String> {
    use crate::auto_backup as auto;
    let base = base_dir();
    let dir = base.join("copias");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    auto::init(app, base.join("auto-backup.json"));
    let view = |v: auto::View| serde_json::to_value(v).map_err(|e| e.to_string());
    let on = view(auto::set(app, Some(dir.clone()))?)?;
    let files = || -> Vec<std::path::PathBuf> {
        std::fs::read_dir(&dir)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    };
    let first = files();
    if first.len() != 1 || !on["error"].is_null() || on["last"].as_u64() == Some(0) {
        return Err(format!("backup automático: {on} com {first:?}"));
    }
    papeo_core::read_backup(&first[0], crate::organizer::now_ms())
        .map_err(|e| format!("backup automático: a cópia não abre: {e}"))?;
    let away = base.join("copias-fora");
    std::fs::rename(&dir, &away).map_err(|e| e.to_string())?;
    auto::now(app)?;
    let lost = view(auto::view(app)?)?;
    if lost["error"].is_null() || dir.exists() {
        return Err(format!("backup automático: pasta ausente: {lost}"));
    }
    std::fs::rename(&away, &dir).map_err(|e| e.to_string())?;
    auto::set(app, None)?;
    if files() != first {
        return Err("backup automático: desligar mexeu nos arquivos".into());
    }
    println!("SELFTEST ok   backup automático: grava, mostra a pasta que sumiu e desliga sem apagar (spec 76)");
    Ok(())
}

/// O e-mail do editor como chegou ao servidor: a imagem embutida, o anexo e
/// nada que seja só do Papeo. Devolve o `Message-ID`.
fn compose_check(raw: &str) -> Result<String, String> {
    let view = papeo_core::mailbox::draft_view(raw.as_bytes())
        .ok_or("e-mail (editor): o recebido não abre")?;
    let html = view.html.unwrap_or_default();
    let files: Vec<(&str, &str)> = view
        .attachments
        .iter()
        .map(|(name, _, bytes)| (name.as_str(), std::str::from_utf8(bytes).unwrap_or("?")))
        .collect();
    let lower = raw.to_lowercase();
    let checks = [
        ("assunto", view.subject == COMPOSE_SUBJECT),
        ("texto", view.text.contains("corpo-do-editor")),
        ("texto no HTML", html.contains("corpo-do-editor")),
        // `draft_view` troca o `cid:` pela imagem embutida: só acha a certa.
        ("imagem", html.contains("src=\"data:image/png;base64,")),
        ("multipart/related", lower.contains("multipart/related")),
        ("Content-ID", lower.contains("content-id: <")),
        ("sem data: na mensagem", !lower.contains("data:image/")),
        (
            "anexo",
            files == [(COMPOSE_FILE, "conteudo do arquivo 6601")],
        ),
        (
            "sem cabeçalho do Papeo",
            !lower.contains("\nx-papeo-") && view.remind_days.is_none(),
        ),
        (
            "sem marcador",
            !html.contains('\u{E000}') && !view.text.contains('\u{E000}'),
        ),
        ("Message-ID", !view.message_id.is_empty()),
    ];
    let bad: Vec<&str> = checks.iter().filter(|c| !c.1).map(|c| c.0).collect();
    if !bad.is_empty() {
        let head: String = raw.chars().take(2500).collect();
        return Err(format!(
            "e-mail (editor): errado em {bad:?}; anexos {files:?}; recebido:\n{head}"
        ));
    }
    Ok(view.message_id)
}

mod perf;
#[cfg(windows)]
mod profiles;

/// Roda o autoteste numa thread e fecha o app com o resultado.
pub fn start(app: &AppHandle, started: Instant) {
    let app = app.clone();
    std::thread::spawn(move || {
        let result = match std::env::args().nth(1).as_deref() {
            Some("--perf") => perf::run(&app, started),
            #[cfg(windows)]
            Some("--profiles") => profiles::run(&app, true),
            #[cfg(windows)]
            Some("--profiles-separate") => profiles::run(&app, false),
            _ => run(&app),
        };
        let code = match result {
            Ok(()) => {
                println!("SELFTEST passou");
                0
            }
            Err(e) => {
                println!("SELFTEST FALHOU: {e}");
                1
            }
        };
        app.exit(code);
    });
}
