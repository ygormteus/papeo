//! Trabalhador do leitor de PDF (spec 36): o mesmo executável com
//! `--pdf-worker`, sem janela nem webview. Lê pedidos de `stdin` e escreve
//! respostas em `stdout`; o PDF malformado que o derrubar não leva o app
//! junto (o perfil de release usa `panic = "abort"`).
//!
//! Enquadramento (nos dois sentidos), tudo em little-endian:
//!
//! ```text
//! u32 tamanho do cabeçalho | u32 tamanho do payload | cabeçalho JSON | payload
//! ```
//!
//! O cabeçalho é um [`Request`] (app → trabalhador) ou um [`Response`]
//! (trabalhador → app); o payload é binário e opcional (tamanho 0): os bytes
//! do PDF em `Open`, a lista de operações (JSON) em `Edit`, o PNG em `Png`,
//! os bytes do arquivo editado em `Bytes` e o JSON das respostas grandes em
//! `Json` (texto, busca, sumário, links), que podem passar do cabeçalho. Os limites ([`MAX_HEADER`] e o do
//! payload, por sentido) são conferidos antes de alocar. `stdout` carrega só
//! quadros: nada mais é impresso nele. O trabalhador não abre arquivos nem
//! usa a rede: só recebe os bytes do app.

use papeo_pdf::edit::{self, EditError, Op, Protect};
use papeo_pdf::{Document, Error, Password, Protection};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::sync::Arc;

/// Primeiro argumento que faz o executável virar trabalhador.
pub const WORKER_ARG: &str = "--pdf-worker";

/// Cabeçalho JSON: pedidos e respostas são pequenos.
pub const MAX_HEADER: usize = 1 << 20;
/// Payload do app para o trabalhador: o PDF (até 500 MB) com folga.
pub const MAX_REQUEST_PAYLOAD: usize = papeo_pdf::MAX_BYTES + (16 << 20);
/// Payload do trabalhador para o app: um PNG de até 40 megapixels em RGB
/// (120 MB, no pior caso sem compressão) ou o arquivo do documento
/// mostrado (`Bytes`; o editado que passa de `MAX_BYTES` não reabre e é
/// recusado antes).
pub const MAX_RESPONSE_PAYLOAD: usize = MAX_REQUEST_PAYLOAD;

/// Pedido do app; o `op` fica no JSON. Senhas vão no cabeçalho (spec 46)
/// como [`Password`], cujo `Debug` não as mostra; os buffers do cabeçalho são
/// zerados depois de lidos e escritos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    /// Payload: os bytes do PDF. Resposta: [`Response::Meta`]. PDF que pede
    /// senha responde `encrypted` e fica guardado para [`Request::Unlock`]
    /// (spec 46 R1), sem o app mandar os bytes de novo.
    Open,
    /// Senha de abertura do PDF guardado por `Open`, ou de dono do aberto
    /// ("Desbloquear permissões…", R9; as operações da lista são
    /// reaplicadas). Resposta: [`Response::Meta`]; erros `wrongPassword`,
    /// `encryptedUnsupported`, `notOwner` (a senha é a de usuário).
    Unlock { password: Password },
    /// Contagem e tamanhos das páginas (pontos, já com `/Rotate`).
    Meta,
    /// Página (base 0) em PNG, `scale` pixels por ponto. Resposta:
    /// [`Response::Png`] com o PNG no payload.
    RenderPng { page: usize, scale: f32 },
    /// Texto da página. Resposta: [`Response::Json`] com [`TextOut`].
    Text { page: usize },
    /// Busca nas páginas `from..to`. Resposta: [`Response::Json`] com
    /// [`FindOut`].
    Find {
        query: String,
        from: usize,
        to: usize,
    },
    /// Sumário. Resposta: [`Response::Json`] com `Vec<`[`OutlineOut`]`>`.
    Outline,
    /// Links da página. Resposta: [`Response::Json`] com
    /// `Vec<`[`LinkOut`]`>`.
    Links { page: usize },
    /// Edição (spec 37): payload com a lista inteira de operações em JSON,
    /// aplicada sobre o PDF como foi aberto; o documento mostrado passa a ser
    /// o editado (lista vazia volta ao original). Resposta:
    /// [`Response::Meta`].
    Edit,
    /// Anotações da página do documento mostrado (spec 37 R11, R13).
    /// Resposta: [`Response::Json`] com `Vec<papeo_pdf::PageAnnotation>`.
    Annots { page: usize },
    /// Bytes do documento mostrado (o editado, se houver), com a proteção
    /// `protect` (spec 46 R15). Resposta: [`Response::Bytes`] com o arquivo
    /// no payload.
    Bytes {
        #[serde(default)]
        protect: Protect,
    },
    /// Campos de formulário da página do documento mostrado (spec 37 R14).
    /// Resposta: [`Response::Json`] com `Vec<papeo_pdf::FormField>`.
    Fields { page: usize },
    /// O documento mostrado com o formulário achatado (R16), sem mudar o
    /// mostrado, com a proteção `protect`. Resposta: [`Response::Bytes`].
    Flatten {
        #[serde(default)]
        protect: Protect,
    },
    /// Trechos de texto da página (spec 37 R21, R22), com as trocas da
    /// lista aplicada e a cor de fundo em volta de cada um. Resposta:
    /// [`Response::Json`] com `Vec<`[`RunOut`]`>`.
    TextRuns { page: usize },
    /// Payload: um PDF que `InsertPages` cita pelo índice (spec 37 R25,
    /// R26), aberto pelo `hayro` antes. Resposta: [`Response::Json`] com
    /// [`SourceOut`]. Abrir outro documento apaga a lista. PDF cifrado:
    /// `password` (spec 46 R20); sem ela, `encrypted`.
    AddSource {
        #[serde(default)]
        password: Password,
    },
    /// As páginas (posições do documento mostrado) num PDF novo (R25), com
    /// a proteção `protect`. Resposta: [`Response::Bytes`].
    Extract {
        pages: Vec<usize>,
        #[serde(default)]
        protect: Protect,
    },
    /// As páginas dos documentos de `AddSource`, na ordem, num PDF só
    /// (R26). Resposta: [`Response::Bytes`].
    Merge,
}

/// Documentos que um trabalhador guarda para `InsertPages`.
pub const MAX_SOURCES: usize = 64;

/// Documento guardado por `AddSource`: a posição na lista e as páginas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceOut {
    pub index: usize,
    pub pages: usize,
}

/// Um trecho de texto e a cor de fundo em volta (para cobrir, R22).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunOut {
    #[serde(flatten)]
    run: papeo_pdf::edit::TextRun,
    background: papeo_pdf::edit::Rgb,
}

/// Resultados de uma busca em lote acima disto: o lote para na página e
/// devolve `next` (a interface continua dali).
pub const MAX_FIND_HITS: usize = 2_000;
/// Tempo de um lote de busca: passou, o lote para na página e devolve
/// `next` (páginas de extração lenta não estouram o prazo do pedido nem
/// prendem os desenhos).
pub const FIND_BUDGET: std::time::Duration = std::time::Duration::from_secs(6);
/// Palavras da camada de texto por página: acima disso o resto da página
/// fica sem seleção (uma página com milhões de glifos travaria a janela).
pub const MAX_TEXT_WORDS: usize = 20_000;

/// Retângulo `[x0, y0, x1, y1]` em pontos, origem no topo.
pub type Rect = [f32; 4];

/// Texto de uma página (`pdf_text`): palavras em ordem lógica e linhas
/// como faixas de `words`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextOut {
    pub words: Vec<WordOut>,
    pub lines: Vec<LineOut>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordOut {
    pub t: String,
    pub r: Rect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineOut {
    pub from: usize,
    pub to: usize,
    pub rtl: bool,
}

/// Lote de busca (`pdf_find`): `next` é a próxima página a buscar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindOut {
    pub hits: Vec<HitOut>,
    pub next: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitOut {
    pub page: usize,
    pub rects: Vec<Rect>,
}

/// Item do sumário (`pdf_outline`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutlineOut {
    pub title: String,
    pub page: Option<usize>,
    pub children: Vec<OutlineOut>,
}

/// Link da página (`pdf_links`): `page` (interno) ou `uri` (externo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkOut {
    pub r: Rect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Response {
    Meta {
        pages: Vec<(f32, f32)>,
        /// Documento com assinatura digital (spec 37 R8).
        #[serde(default)]
        signed: bool,
        /// Documento com formulário (spec 37 R16).
        #[serde(default)]
        form: bool,
        /// Proteção do PDF cifrado (spec 46), nunca a senha.
        #[serde(default)]
        protection: Option<Protection>,
    },
    Png,
    /// O payload é o arquivo do documento mostrado.
    Bytes,
    /// O payload é um JSON (ver o pedido).
    Json,
    /// Código para o app: `notPdf`, `encrypted`, `wrongPassword`,
    /// `encryptedUnsupported`, `notOwner`, `tooLarge`, `corrupt`, `notOpen`,
    /// `pageOutOfRange`, `badScale`; na edição, `editUnsupported`,
    /// `charset`, `annotOutOfRange`, `formField`, `badEdit`, `editVerify`,
    /// `perm<Bit>` (`permAnnotate`, `permFill`, `permModify`, `permAssemble`,
    /// `permCopy`) e `ownerRequired`.
    Error {
        code: String,
    },
}

#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    /// Tamanho declarado acima do limite.
    TooLarge,
    /// A entrada acabou no meio de um quadro.
    Truncated,
    /// Cabeçalho que não é um JSON do tipo esperado.
    BadHeader(String),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::Io(e) => write!(f, "io: {e}"),
            FrameError::TooLarge => write!(f, "frame over the limit"),
            FrameError::Truncated => write!(f, "truncated frame"),
            FrameError::BadHeader(e) => write!(f, "bad header: {e}"),
        }
    }
}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        FrameError::Io(e)
    }
}

/// Escreve um quadro (não dá `flush`).
pub fn write_frame<W: Write, H: Serialize>(
    w: &mut W,
    header: &H,
    payload: &[u8],
) -> Result<(), FrameError> {
    // O cabeçalho pode levar uma senha: o buffer é zerado ao sair.
    let header = zeroize::Zeroizing::new(
        serde_json::to_vec(header).map_err(|e| FrameError::BadHeader(e.to_string()))?,
    );
    let (hlen, plen) = match (u32::try_from(header.len()), u32::try_from(payload.len())) {
        (Ok(h), Ok(p)) => (h, p),
        _ => return Err(FrameError::TooLarge),
    };
    w.write_all(&hlen.to_le_bytes())?;
    w.write_all(&plen.to_le_bytes())?;
    w.write_all(&header)?;
    w.write_all(payload)?;
    Ok(())
}

/// Lê até `buf.len()` bytes; devolve quantos vieram (menos só no fim).
fn read_full<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}

/// Lê um quadro. `None`: a entrada acabou entre dois quadros (fim normal).
pub fn read_frame<R: Read, H: DeserializeOwned>(
    r: &mut R,
    max_payload: usize,
) -> Result<Option<(H, Vec<u8>)>, FrameError> {
    let mut prefix = [0u8; 8];
    match read_full(r, &mut prefix)? {
        0 => return Ok(None),
        8 => {}
        _ => return Err(FrameError::Truncated),
    }
    let hlen = u32::from_le_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]) as usize;
    let plen = u32::from_le_bytes([prefix[4], prefix[5], prefix[6], prefix[7]]) as usize;
    if hlen > MAX_HEADER || plen > max_payload {
        return Err(FrameError::TooLarge);
    }
    let mut header = zeroize::Zeroizing::new(vec![0u8; hlen]);
    if read_full(r, &mut header)? != hlen {
        return Err(FrameError::Truncated);
    }
    // Sem reservar o tamanho declarado de uma vez: um quadro truncado com
    // tamanho enorme não deve alocar tudo.
    let mut payload = Vec::with_capacity(plen.min(16 << 20));
    let got = r.by_ref().take(plen as u64).read_to_end(&mut payload)?;
    if got != plen {
        return Err(FrameError::Truncated);
    }
    let header =
        serde_json::from_slice(&header).map_err(|e| FrameError::BadHeader(e.to_string()))?;
    Ok(Some((header, payload)))
}

fn error_code(e: &Error) -> &'static str {
    match e {
        Error::NotPdf => "notPdf",
        Error::Encrypted => "encrypted",
        Error::WrongPassword => "wrongPassword",
        Error::EncryptedUnsupported => "encryptedUnsupported",
        Error::TooLarge => "tooLarge",
        Error::Corrupt(_) | Error::NoPage => "corrupt",
        Error::PageOutOfRange(_) => "pageOutOfRange",
        Error::BadScale => "badScale",
    }
}

fn error(code: &str) -> (Response, Vec<u8>) {
    (
        Response::Error {
            code: code.to_string(),
        },
        Vec::new(),
    )
}

fn meta(doc: &Document) -> (Response, Vec<u8>) {
    let pages: Result<Vec<_>, _> = (0..doc.page_count()).map(|i| doc.page_size(i)).collect();
    match pages {
        Ok(pages) => (
            Response::Meta {
                pages,
                signed: doc.is_signed(),
                form: doc.has_form(),
                protection: doc.protection().cloned(),
            },
            Vec::new(),
        ),
        Err(e) => error(error_code(&e)),
    }
}

fn json<T: Serialize>(value: &T) -> (Response, Vec<u8>) {
    match serde_json::to_vec(value) {
        Ok(bytes) => (Response::Json, bytes),
        Err(_) => error("corrupt"),
    }
}

fn text(doc: &Document, page: usize) -> (Response, Vec<u8>) {
    match doc.text(page) {
        Ok(text) => json(&TextOut {
            words: text
                .words
                .into_iter()
                .take(MAX_TEXT_WORDS)
                .map(|w| WordOut {
                    t: w.text,
                    r: w.rect,
                })
                .collect(),
            lines: text
                .lines
                .into_iter()
                .filter(|l| l.words.start < MAX_TEXT_WORDS)
                .map(|l| LineOut {
                    from: l.words.start,
                    to: l.words.end.min(MAX_TEXT_WORDS),
                    rtl: l.rtl,
                })
                .collect(),
        }),
        Err(e) => error(error_code(&e)),
    }
}

fn find(doc: &Document, query: &str, from: usize, to: usize) -> (Response, Vec<u8>) {
    let count = doc.page_count();
    let to = to.min(count);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut hits = Vec::new();
    let mut next = from.max(to);
    let started = std::time::Instant::now();
    doc.find_range(query, from..to, &stop, |page, found| {
        hits.extend(found.into_iter().map(|h| HitOut {
            page: h.page,
            rects: h.rects,
        }));
        next = page + 1;
        if hits.len() > MAX_FIND_HITS || started.elapsed() >= FIND_BUDGET {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    json(&FindOut {
        hits,
        next: (next < count).then_some(next),
    })
}

fn outline_out(items: &[papeo_pdf::OutlineItem]) -> Vec<OutlineOut> {
    items
        .iter()
        .map(|i| OutlineOut {
            title: i.title.clone(),
            page: i.page,
            children: outline_out(&i.children),
        })
        .collect()
}

fn links(doc: &Document, page: usize) -> (Response, Vec<u8>) {
    match doc.links(page) {
        Ok(links) => json(
            &links
                .into_iter()
                .map(|l| match l.target {
                    papeo_pdf::LinkTarget::Page(p) => LinkOut {
                        r: l.rect,
                        page: Some(p),
                        uri: None,
                    },
                    papeo_pdf::LinkTarget::Uri(u) => LinkOut {
                        r: l.rect,
                        page: None,
                        uri: Some(u),
                    },
                })
                .collect::<Vec<_>>(),
        ),
        Err(e) => error(error_code(&e)),
    }
}

/// Documentos do trabalhador: o PDF como foi aberto e, depois de uma
/// edição, o arquivo editado (que é o mostrado).
#[derive(Default)]
pub struct State {
    original: Option<Document>,
    edited: Option<Document>,
    /// A lista que montou o `edited`.
    ops: Vec<Op>,
    /// Documentos que `InsertPages` cita (R25, R26).
    sources: Vec<Document>,
    /// PDF aberto que pede senha, à espera de `Unlock` (spec 46 R1).
    pending: Option<Arc<Vec<u8>>>,
}

impl State {
    /// O documento mostrado (desenho, texto, busca, links).
    fn shown(&self) -> Option<&Document> {
        self.edited.as_ref().or(self.original.as_ref())
    }
}

fn edit_code(e: &EditError) -> &'static str {
    match e {
        EditError::Permission(p) => match p {
            papeo_pdf::Perm::Print => "permPrint",
            papeo_pdf::Perm::Copy => "permCopy",
            papeo_pdf::Perm::Annotate => "permAnnotate",
            papeo_pdf::Perm::Fill => "permFill",
            papeo_pdf::Perm::Modify => "permModify",
            papeo_pdf::Perm::Assemble => "permAssemble",
        },
        EditError::OwnerRequired => "ownerRequired",
        EditError::Unsupported => "editUnsupported",
        EditError::UpgradeBlocked("samePassword") => "upgradeSamePassword",
        EditError::UpgradeBlocked(_) => "upgradePassword",
        EditError::Charset(_) => "charset",
        EditError::PageOutOfRange(_) => "pageOutOfRange",
        EditError::AnnotationOutOfRange { .. } => "annotOutOfRange",
        EditError::FormField { .. } => "formField",
        EditError::FieldNotFound => "fieldNotFound",
        EditError::ReadOnly => "fieldReadOnly",
        EditError::Invalid(_) => "badEdit",
        EditError::Verify(_) => "editVerify",
        EditError::TextLocked(_) => "textLocked",
    }
}

fn apply_edit(state: &mut State, payload: &[u8]) -> (Response, Vec<u8>) {
    let Some(original) = state.original.as_ref() else {
        return error("notOpen");
    };
    let Ok(ops) = serde_json::from_slice::<Vec<Op>>(payload) else {
        return error("badEdit");
    };
    if ops.is_empty() {
        state.edited = None;
        state.ops = Vec::new();
        return meta(original);
    }
    let bytes = match edit::build_with(original, &state.sources, &ops) {
        Ok(bytes) => bytes,
        Err(e) => return error(edit_code(&e)),
    };
    // `build` já reabriu o arquivo para conferir; abrir de novo aqui é o
    // documento que passa a ser mostrado (com a senha do original).
    match original.reopen(bytes) {
        Ok(doc) => {
            let reply = meta(&doc);
            state.edited = Some(doc);
            state.ops = ops;
            reply
        }
        Err(_) => error("editVerify"),
    }
}

/// Trechos do original com as trocas da lista; o fundo vem da página
/// mostrada (com as outras alterações).
fn text_runs(state: &State, page: usize) -> (Response, Vec<u8>) {
    let (Some(original), Some(shown)) = (state.original.as_ref(), state.shown()) else {
        return error("notOpen");
    };
    let runs = match edit::text_runs_with(original, &state.sources, &state.ops, page) {
        Ok(runs) => runs,
        // Conteúdo que não dá para ler: nada para trocar (cobrir continua).
        Err(EditError::Unsupported) => Vec::new(),
        Err(e) => return error(edit_code(&e)),
    };
    let rects: Vec<[f32; 4]> = runs.iter().map(|r| r.rect).collect();
    let backgrounds = match shown.render(page, 1.0) {
        Ok(pixels) => papeo_pdf::edit::backgrounds(&pixels, &rects),
        Err(_) => vec![
            papeo_pdf::edit::Rgb {
                r: 1.0,
                g: 1.0,
                b: 1.0
            };
            runs.len()
        ],
    };
    let out: Vec<RunOut> = runs
        .into_iter()
        .zip(backgrounds)
        .map(|(run, background)| RunOut { run, background })
        .collect();
    json(&out)
}

/// Abre o PDF guardado com a senha de abertura, ou reabre o aberto com a de
/// dono (spec 46 R2, R9).
fn unlock(state: &mut State, password: &Password) -> (Response, Vec<u8>) {
    if let Some(bytes) = state.pending.clone() {
        return match Document::open_shared(bytes, password) {
            Ok(opened) => {
                let reply = meta(&opened);
                *state = State {
                    original: Some(opened),
                    ..State::default()
                };
                reply
            }
            Err(e) => error(error_code(&e)),
        };
    }
    let Some(original) = state.original.as_ref() else {
        return error("notOpen");
    };
    let opened = match Document::open_shared(original.shared_bytes(), password) {
        Ok(doc) => doc,
        Err(e) => return error(error_code(&e)),
    };
    if !opened.protection().is_some_and(|p| p.owner) {
        return error("notOwner");
    }
    // A lista montada de novo, agora com tudo liberado.
    let edited = if state.ops.is_empty() {
        None
    } else {
        match edit::build_with(&opened, &state.sources, &state.ops).map(|b| opened.reopen(b)) {
            Ok(Ok(doc)) => Some(doc),
            _ => return error("editVerify"),
        }
    };
    state.original = Some(opened);
    state.edited = edited;
    match state.shown() {
        Some(doc) => meta(doc),
        None => error("notOpen"),
    }
}

/// Arquivo pronto (`build`, extrair, achatar) com a proteção pedida.
fn protected(
    doc: &Document,
    built: Result<Vec<u8>, EditError>,
    protect: &Protect,
) -> (Response, Vec<u8>) {
    match built.and_then(|bytes| edit::protect(doc, bytes, protect)) {
        Ok(bytes) => (Response::Bytes, bytes),
        Err(e) => error(edit_code(&e)),
    }
}

/// Um pedido sobre o estado do trabalhador.
pub fn handle(state: &mut State, request: Request, payload: Vec<u8>) -> (Response, Vec<u8>) {
    if let Request::Open = request {
        let bytes = Arc::new(payload);
        return match Document::open_shared(bytes.clone(), &Password::default()) {
            Ok(opened) => {
                let reply = meta(&opened);
                *state = State {
                    original: Some(opened),
                    ..State::default()
                };
                reply
            }
            Err(e) => {
                // Pede senha: guarda os bytes para `Unlock` (R1).
                *state = State {
                    pending: (e == Error::Encrypted).then_some(bytes),
                    ..State::default()
                };
                error(error_code(&e))
            }
        };
    }
    if let Request::Unlock { password } = &request {
        return unlock(state, password);
    }
    if let Request::Edit = request {
        return apply_edit(state, &payload);
    }
    if let Request::TextRuns { page } = request {
        return text_runs(state, page);
    }
    if let Request::AddSource { password } = &request {
        if state.sources.len() >= MAX_SOURCES {
            return error("badEdit");
        }
        return match Document::open_with_password(payload, password) {
            Ok(doc) => {
                let out = SourceOut {
                    index: state.sources.len(),
                    pages: doc.page_count(),
                };
                state.sources.push(doc);
                json(&out)
            }
            Err(e) => error(error_code(&e)),
        };
    }
    if let Request::Merge = request {
        return match edit::merge(&state.sources) {
            Ok(bytes) => (Response::Bytes, bytes),
            Err(e) => error(edit_code(&e)),
        };
    }
    let Some(doc) = state.shown() else {
        return error("notOpen");
    };
    match request {
        Request::Open
        | Request::Unlock { .. }
        | Request::Edit
        | Request::TextRuns { .. }
        | Request::AddSource { .. }
        | Request::Merge => {
            unreachable!("tratados acima")
        }
        Request::Extract { pages, protect } => protected(doc, edit::extract(doc, &pages), &protect),
        Request::Meta => meta(doc),
        Request::RenderPng { page, scale } => match doc.render_png(page, scale) {
            Ok(png) => (Response::Png, png),
            Err(e) => error(error_code(&e)),
        },
        Request::Text { page } => text(doc, page),
        Request::Find { query, from, to } => find(doc, &query, from, to),
        Request::Outline => json(&outline_out(doc.outline())),
        Request::Links { page } => links(doc, page),
        Request::Annots { page } => match doc.annotations(page) {
            Ok(list) => json(&list),
            Err(e) => error(error_code(&e)),
        },
        Request::Bytes { protect } => protected(doc, Ok(doc.bytes().to_vec()), &protect),
        Request::Fields { page } => match doc.fields(page) {
            Ok(list) => json(&list),
            Err(e) => error(error_code(&e)),
        },
        Request::Flatten { protect } => protected(doc, edit::flatten(doc), &protect),
    }
}

/// Laço do trabalhador: devolve o código de saída do processo. Fim da
/// entrada (o app fechou o pipe ou morreu) encerra sem erro.
pub fn run() -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = io::BufReader::new(stdin.lock());
    let mut output = io::BufWriter::new(stdout.lock());
    let mut doc = State::default();
    loop {
        let (request, payload) = match read_frame::<_, Request>(&mut input, MAX_REQUEST_PAYLOAD) {
            Ok(Some(frame)) => frame,
            Ok(None) => return 0,
            Err(_) => return 2,
        };
        let (response, out) = handle(&mut doc, request, payload);
        if write_frame(&mut output, &response, &out).is_err() || output.flush().is_err() {
            return 3;
        }
    }
}

/// `sample_pdf` protegido com AES-256: senha de abertura `abrir`, de dono
/// `dono` e só imprimir liberado (spec 46), para os testes e o autoteste.
#[cfg(any(test, feature = "selftest"))]
pub fn protected_pdf() -> Vec<u8> {
    let doc = Document::open(sample_pdf()).expect("sample");
    edit::protect(
        &doc,
        sample_pdf(),
        &Protect::New {
            user: Password::from("abrir"),
            owner: Password::from("dono"),
            permissions: papeo_pdf::Permissions {
                print: true,
                print_high: true,
                ..papeo_pdf::Permissions::NONE
            },
        },
    )
    .expect("protege")
}

/// PDF de uma página (200x300 pontos, com texto, um item de sumário, um
/// link externo e um interno) para os testes e o autoteste.
#[cfg(any(test, feature = "selftest"))]
pub fn sample_pdf() -> Vec<u8> {
    let content = "BT /F1 24 Tf 20 250 Td (Hello World) Tj ET\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> /Annots [8 0 R 9 0 R] >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Outlines /First 7 0 R /Last 7 0 R /Count 1 >>".to_string(),
        "<< /Title (Inicio) /Parent 6 0 R /Dest [3 0 R /Fit] >>".to_string(),
        "<< /Type /Annot /Subtype /Link /Rect [20 240 150 270]          /A << /S /URI /URI (https://example.com/) >> >>"
            .to_string(),
        "<< /Type /Annot /Subtype /Link /Rect [20 20 60 40] /Dest [3 0 R /Fit] >>".to_string(),
    ];
    pdf_of(&objects)
}

/// PDF de uma página com formulário (spec 37 R14): um campo de texto
/// `nome` e uma caixa `aceito`, para o autoteste.
#[cfg(any(test, feature = "selftest"))]
pub fn form_pdf() -> Vec<u8> {
    let on = "0 0 0 rg 2 2 12 12 re f";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] /DA (/Helv 0 Tf 0 g) >> >>"
            .to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Annots [4 0 R 5 0 R] >>"
            .to_string(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (nome) /Rect [20 250 180 270] /V (Ana) >>"
            .to_string(),
        "<< /Type /Annot /Subtype /Widget /FT /Btn /T (aceito) /Rect [20 220 36 236] /V /Off \
         /AS /Off /AP << /N << /Sim 6 0 R /Off 7 0 R >> >> >>"
            .to_string(),
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 16 16] /Length {} >>\nstream\n{on}\nendstream",
            on.len() + 1
        ),
        "<< /Type /XObject /Subtype /Form /BBox [0 0 16 16] /Length 0 >>\nstream\n\nendstream"
            .to_string(),
    ];
    pdf_of(&objects)
}

/// Arquivo com os objetos `1..` na ordem e a tabela de referência.
#[cfg(any(test, feature = "selftest"))]
fn pdf_of(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// PDF de `n` páginas A4 com 40 linhas de texto cada (R15, R17), para o
/// autoteste.
#[cfg(feature = "selftest")]
pub fn long_pdf(n: usize) -> Vec<u8> {
    let mut objects: Vec<(usize, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (
            3,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .into(),
        ),
    ];
    let mut kids = String::new();
    for i in 0..n {
        let page = 4 + 2 * i;
        kids.push_str(&format!("{page} 0 R "));
        let content: String = (0..40)
            .map(|j| {
                let y = 800 - j * 19;
                format!("BT /F1 11 Tf 50 {y} Td (Pagina {i} linha {j}: texto de exemplo) Tj ET\n")
            })
            .collect();
        objects.push((
            page,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R \
                 /Resources << /Font << /F1 3 0 R >> >> >>",
                page + 1
            ),
        ));
        objects.push((
            page + 1,
            format!(
                "<< /Length {} >>\nstream\n{content}endstream",
                content.len()
            ),
        ));
    }
    objects.push((2, format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>")));
    objects.sort_by_key(|o| o.0);
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (n, body) in &objects {
        offsets.push(out.len());
        out.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(header: &impl Serialize, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        write_frame(&mut out, header, payload).unwrap();
        out
    }

    fn read(bytes: &[u8], max: usize) -> Result<Option<(Request, Vec<u8>)>, FrameError> {
        read_frame(&mut &bytes[..], max)
    }

    #[test]
    fn round_trip_with_and_without_payload() {
        let req = Request::RenderPng {
            page: 7,
            scale: 1.5,
        };
        let bytes = frame(&req, &[]);
        assert_eq!(read(&bytes, 10).unwrap(), Some((req, vec![])));
        let bytes = frame(&Request::Open, b"%PDF-1.7 ...");
        let (got, payload) = read(&bytes, 100).unwrap().unwrap();
        assert_eq!(got, Request::Open);
        assert_eq!(payload, b"%PDF-1.7 ...");
    }

    #[test]
    fn two_frames_then_clean_end() {
        let mut bytes = frame(&Request::Meta, &[]);
        bytes.extend(frame(&Request::Open, &[1, 2, 3]));
        let mut r = &bytes[..];
        assert_eq!(
            read_frame::<_, Request>(&mut r, 10).unwrap().unwrap().0,
            Request::Meta
        );
        assert_eq!(
            read_frame::<_, Request>(&mut r, 10).unwrap().unwrap().1,
            vec![1, 2, 3]
        );
        assert!(read_frame::<_, Request>(&mut r, 10).unwrap().is_none());
    }

    #[test]
    fn payload_over_the_limit_is_refused_before_reading_it() {
        let bytes = frame(&Request::Open, &[0u8; 11]);
        assert!(matches!(read(&bytes, 10), Err(FrameError::TooLarge)));
        assert!(read(&bytes, 11).unwrap().is_some());
    }

    #[test]
    fn header_over_the_limit_is_refused() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(MAX_HEADER as u32 + 1).to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        assert!(matches!(read(&bytes, 10), Err(FrameError::TooLarge)));
    }

    #[test]
    fn huge_declared_payload_does_not_allocate_it() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&(MAX_REQUEST_PAYLOAD as u32).to_le_bytes());
        bytes.extend_from_slice(b"{}");
        assert!(matches!(
            read(&bytes, MAX_REQUEST_PAYLOAD),
            Err(FrameError::Truncated)
        ));
    }

    #[test]
    fn truncated_frames_are_errors_not_clean_ends() {
        let bytes = frame(&Request::Open, b"abcdef");
        // Em cada ponto de corte, exceto no começo (fim normal).
        for cut in 1..bytes.len() {
            assert!(
                matches!(read(&bytes[..cut], 100), Err(FrameError::Truncated)),
                "corte em {cut}"
            );
        }
        assert!(read(&bytes[..0], 100).unwrap().is_none());
    }

    #[test]
    fn bad_header_is_reported() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&4u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"nope");
        assert!(matches!(read(&bytes, 10), Err(FrameError::BadHeader(_))));
        // JSON válido de outro tipo.
        let bytes = frame(&serde_json::json!({ "op": "boom" }), &[]);
        assert!(matches!(read(&bytes, 10), Err(FrameError::BadHeader(_))));
    }

    #[test]
    fn handle_open_meta_render() {
        let mut doc = State::default();
        assert_eq!(
            handle(&mut doc, Request::Meta, vec![]).0,
            Response::Error {
                code: "notOpen".into()
            }
        );
        let (resp, _) = handle(&mut doc, Request::Open, sample_pdf());
        assert_eq!(
            resp,
            Response::Meta {
                pages: vec![(200.0, 300.0)],
                signed: false,
                form: false,
                protection: None,
            }
        );
        assert_eq!(handle(&mut doc, Request::Meta, vec![]).0, resp);
        let (resp, png) = handle(
            &mut doc,
            Request::RenderPng {
                page: 0,
                scale: 1.0,
            },
            vec![],
        );
        assert_eq!(resp, Response::Png);
        assert!(png.starts_with(b"\x89PNG"));
        for (req, code) in [
            (
                Request::RenderPng {
                    page: 1,
                    scale: 1.0,
                },
                "pageOutOfRange",
            ),
            (
                Request::RenderPng {
                    page: 0,
                    scale: -1.0,
                },
                "badScale",
            ),
        ] {
            assert_eq!(
                handle(&mut doc, req, vec![]).0,
                Response::Error { code: code.into() }
            );
        }
    }

    /// PDF de `n` páginas 600x300 com o mesmo conteúdo.
    fn many_pages_pdf(content: &str, n: usize) -> Vec<u8> {
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 5 + i)).collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
            format!(
                "<< /Length {} >>
stream
{content}endstream",
                content.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        for _ in 0..n {
            objects.push(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 300] /Contents 3 0 R                  /Resources << /Font << /F1 4 0 R >> >> >>"
                    .to_string(),
            );
        }
        let mut out = b"%PDF-1.7
"
        .to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(
                format!(
                    "{} 0 obj
{body}
endobj
",
                    i + 1
                )
                .as_bytes(),
            );
        }
        let xref = out.len();
        out.extend_from_slice(
            format!(
                "xref
0 {}
0000000000 65535 f 
",
                objects.len() + 1
            )
            .as_bytes(),
        );
        for off in offsets {
            out.extend_from_slice(
                format!(
                    "{off:010} 00000 n 
"
                )
                .as_bytes(),
            );
        }
        out.extend_from_slice(
            format!(
                "trailer
<< /Size {} /Root 1 0 R >>
startxref
{xref}
%%EOF
",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    fn json_of<T: DeserializeOwned>(doc: &mut State, req: Request) -> T {
        let (resp, bytes) = handle(doc, req, vec![]);
        assert_eq!(resp, Response::Json);
        serde_json::from_slice(&bytes).unwrap()
    }

    #[test]
    fn handle_text_find_outline_links() {
        let mut doc = State::default();
        handle(&mut doc, Request::Open, sample_pdf());
        let text: TextOut = json_of(&mut doc, Request::Text { page: 0 });
        let words: Vec<&str> = text.words.iter().map(|w| w.t.as_str()).collect();
        assert_eq!(words, ["Hello", "World"]);
        assert_eq!(
            text.lines,
            [LineOut {
                from: 0,
                to: 2,
                rtl: false
            }]
        );
        // Origem no topo: a linha de base em y=250 fica perto de 50.
        assert!(text.words[0].r[1] < 60.0 && text.words[0].r[3] > 40.0);

        let found: FindOut = json_of(
            &mut doc,
            Request::Find {
                query: "WORLD".into(),
                from: 0,
                to: 25,
            },
        );
        assert_eq!(found.next, None);
        assert_eq!(found.hits.len(), 1);
        assert_eq!(found.hits[0].page, 0);
        assert_eq!(found.hits[0].rects.len(), 1);
        let past: FindOut = json_of(
            &mut doc,
            Request::Find {
                query: "hello".into(),
                from: 5,
                to: 30,
            },
        );
        assert_eq!(
            past,
            FindOut {
                hits: vec![],
                next: None
            }
        );

        let outline: Vec<OutlineOut> = json_of(&mut doc, Request::Outline);
        assert_eq!(
            outline,
            [OutlineOut {
                title: "Inicio".into(),
                page: Some(0),
                children: vec![]
            }]
        );

        let links: Vec<LinkOut> = json_of(&mut doc, Request::Links { page: 0 });
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].uri.as_deref(), Some("https://example.com/"));
        assert_eq!(links[0].page, None);
        assert_eq!(links[1].page, Some(0));
        // Retângulo com origem no topo: y de 300-270 a 300-240.
        assert_eq!(links[0].r, [20.0, 30.0, 150.0, 60.0]);

        assert_eq!(
            handle(&mut doc, Request::Text { page: 3 }, vec![]).0,
            Response::Error {
                code: "pageOutOfRange".into()
            }
        );
    }

    #[test]
    fn find_stops_the_batch_after_too_many_hits() {
        let line = "x ".repeat(120);
        let mut content = String::new();
        for n in 0..30 {
            content.push_str(&format!(
                "BT /F1 4 Tf 5 {} Td ({line}) Tj ET
",
                290 - n * 9
            ));
        }
        let mut doc = State::default();
        let pdf = many_pages_pdf(&content, 3);
        assert!(matches!(
            handle(&mut doc, Request::Open, pdf).0,
            Response::Meta { .. }
        ));
        let found: FindOut = json_of(
            &mut doc,
            Request::Find {
                query: "x".into(),
                from: 0,
                to: 3,
            },
        );
        // 3 600 por página: para na primeira e continua na segunda.
        assert!(found.hits.len() > MAX_FIND_HITS);
        assert!(found.hits.iter().all(|h| h.page == 0));
        assert_eq!(found.next, Some(1));
    }

    #[test]
    fn text_layer_is_capped_per_page() {
        let line = "x ".repeat(150);
        let mut content = String::new();
        for n in 0..140 {
            content.push_str(&format!(
                "BT /F1 1.5 Tf 5 {:.1} Td ({line}) Tj ET
",
                295.0 - f64::from(n) * 2.0
            ));
        }
        let mut doc = State::default();
        handle(&mut doc, Request::Open, many_pages_pdf(&content, 1));
        let text: TextOut = json_of(&mut doc, Request::Text { page: 0 });
        assert_eq!(text.words.len(), MAX_TEXT_WORDS);
        assert!(!text.lines.is_empty());
        assert!(text
            .lines
            .iter()
            .all(|l| l.from < l.to && l.to <= MAX_TEXT_WORDS));
    }

    #[test]
    fn handle_open_errors_are_codes() {
        let mut doc = State::default();
        for (bytes, code) in [
            (b"hello".to_vec(), "notPdf"),
            (b"%PDF-1.7\ngarbage".to_vec(), "corrupt"),
        ] {
            assert_eq!(
                handle(&mut doc, Request::Open, bytes).0,
                Response::Error { code: code.into() }
            );
            assert!(doc.shown().is_none());
        }
    }

    fn edit(doc: &mut State, ops: &str) -> Response {
        handle(doc, Request::Edit, ops.as_bytes().to_vec()).0
    }

    #[test]
    fn edit_shows_the_edited_document_and_empty_list_goes_back() {
        let mut doc = State::default();
        assert_eq!(
            edit(&mut doc, "[]"),
            Response::Error {
                code: "notOpen".into()
            }
        );
        let original = sample_pdf();
        handle(&mut doc, Request::Open, original.clone());
        let ops = r#"[{"op":"addText","page":0,"at":{"x":20,"y":20},"text":"Inserido","size":12,"color":{"r":0,"g":0,"b":0}}]"#;
        assert!(matches!(edit(&mut doc, ops), Response::Meta { .. }));
        let text: TextOut = json_of(&mut doc, Request::Text { page: 0 });
        assert!(text.words.iter().any(|w| w.t == "Inserido"));
        let (resp, bytes) = handle(
            &mut doc,
            Request::Bytes {
                protect: Protect::Keep,
            },
            vec![],
        );
        assert_eq!(resp, Response::Bytes);
        assert!(bytes.len() > original.len() && bytes.starts_with(&original));

        // A lista é sempre a inteira, sobre o original: reaplicar não acumula.
        assert!(matches!(edit(&mut doc, ops), Response::Meta { .. }));
        let text: TextOut = json_of(&mut doc, Request::Text { page: 0 });
        assert_eq!(text.words.iter().filter(|w| w.t == "Inserido").count(), 1);

        assert!(matches!(edit(&mut doc, "[]"), Response::Meta { .. }));
        assert_eq!(
            handle(
                &mut doc,
                Request::Bytes {
                    protect: Protect::Keep
                },
                vec![]
            )
            .1,
            original
        );
    }

    #[test]
    fn edit_errors_are_codes_and_keep_the_shown_document() {
        let mut doc = State::default();
        handle(&mut doc, Request::Open, sample_pdf());
        for (ops, code) in [
            ("nada", "badEdit"),
            (r#"[{"op":"formatDisk"}]"#, "badEdit"),
            (
                r#"[{"op":"addText","page":0,"at":{"x":1,"y":1},"text":"日本","size":12,"color":{"r":0,"g":0,"b":0}}]"#,
                "charset",
            ),
            (
                r#"[{"op":"deleteAnnotation","page":0,"index":99}]"#,
                "annotOutOfRange",
            ),
            (
                r#"[{"op":"cover","page":9,"rect":{"x":1,"y":1,"w":2,"h":2},"color":{"r":1,"g":1,"b":1}}]"#,
                "pageOutOfRange",
            ),
            (
                r#"[{"op":"setField","name":"nada","value":{"type":"text","text":"x"}}]"#,
                "fieldNotFound",
            ),
        ] {
            assert_eq!(
                edit(&mut doc, ops),
                Response::Error { code: code.into() },
                "{ops}"
            );
        }
        assert_eq!(
            handle(
                &mut doc,
                Request::Bytes {
                    protect: Protect::Keep
                },
                vec![]
            )
            .1,
            sample_pdf()
        );
    }

    const OUTRA: &str = "BT /F1 12 Tf 10 100 Td (Outra) Tj ET ";

    #[test]
    fn sources_insert_extract_and_merge() {
        let mut doc = State::default();
        assert_eq!(
            handle(
                &mut doc,
                Request::AddSource {
                    password: Password::default()
                },
                b"lixo".to_vec()
            )
            .0,
            Response::Error {
                code: "notPdf".into()
            }
        );
        let (resp, bytes) = handle(
            &mut doc,
            Request::AddSource {
                password: Password::default(),
            },
            many_pages_pdf(OUTRA, 2),
        );
        assert_eq!(resp, Response::Json);
        let out: SourceOut = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(out, SourceOut { index: 0, pages: 2 });
        // Abrir apaga a lista.
        handle(&mut doc, Request::Open, sample_pdf());
        let ops = r#"[{"op":"insertPages","at":0,"source":0}]"#;
        assert_eq!(
            edit(&mut doc, ops),
            Response::Error {
                code: "badEdit".into()
            }
        );
        handle(
            &mut doc,
            Request::AddSource {
                password: Password::default(),
            },
            many_pages_pdf(OUTRA, 2),
        );
        let Response::Meta { pages, .. } = edit(&mut doc, ops) else {
            panic!("meta");
        };
        let n = pages.len();
        assert!(n > 2);
        let text: TextOut = json_of(&mut doc, Request::Text { page: 1 });
        assert!(text.words.iter().any(|w| w.t == "Outra"));
        // Extrair parte do documento mostrado (com a inserção).
        let (resp, bytes) = handle(
            &mut doc,
            Request::Extract {
                pages: vec![0, n - 1],
                protect: Protect::Keep,
            },
            vec![],
        );
        assert_eq!(resp, Response::Bytes);
        assert_eq!(Document::open(bytes).unwrap().page_count(), 2);
        assert_eq!(
            handle(
                &mut doc,
                Request::Extract {
                    pages: vec![n],
                    protect: Protect::Keep
                },
                vec![]
            )
            .0,
            Response::Error {
                code: "pageOutOfRange".into()
            }
        );
        // Juntar usa só a lista (o documento aberto não entra).
        let mut merge = State::default();
        assert!(matches!(
            handle(&mut merge, Request::Merge, vec![]).0,
            Response::Error { .. }
        ));
        handle(
            &mut merge,
            Request::AddSource {
                password: Password::default(),
            },
            sample_pdf(),
        );
        handle(
            &mut merge,
            Request::AddSource {
                password: Password::default(),
            },
            many_pages_pdf(OUTRA, 2),
        );
        let (resp, bytes) = handle(&mut merge, Request::Merge, vec![]);
        assert_eq!(resp, Response::Bytes);
        assert_eq!(Document::open(bytes).unwrap().page_count(), n);
    }

    #[test]
    fn fields_and_flatten_answer_on_the_shown_document() {
        let mut doc = State::default();
        handle(&mut doc, Request::Open, sample_pdf());
        let fields: Vec<serde_json::Value> = json_of(&mut doc, Request::Fields { page: 0 });
        assert!(fields.is_empty());
        let (resp, _) = handle(&mut doc, Request::Fields { page: 9 }, vec![]);
        assert!(matches!(resp, Response::Error { .. }));
        let (resp, bytes) = handle(
            &mut doc,
            Request::Flatten {
                protect: Protect::Keep,
            },
            vec![],
        );
        assert_eq!(resp, Response::Bytes);
        assert!(bytes.starts_with(&sample_pdf()));
        // O mostrado não muda.
        assert_eq!(
            handle(
                &mut doc,
                Request::Bytes {
                    protect: Protect::Keep
                },
                vec![]
            )
            .1,
            sample_pdf()
        );

        // Com formulário: os campos vêm e a cópia achatada não tem nenhum.
        handle(&mut doc, Request::Open, form_pdf());
        let fields: Vec<serde_json::Value> = json_of(&mut doc, Request::Fields { page: 0 });
        assert_eq!(fields.len(), 2);
        let (_, flat) = handle(
            &mut doc,
            Request::Flatten {
                protect: Protect::Keep,
            },
            vec![],
        );
        let flat = Document::open(flat).unwrap();
        assert!(!flat.has_form() && flat.fields(0).unwrap().is_empty());
    }

    #[test]
    fn text_runs_come_with_background_and_refusal() {
        let mut doc = State::default();
        handle(&mut doc, Request::Open, sample_pdf());
        let runs: Vec<serde_json::Value> = json_of(&mut doc, Request::TextRuns { page: 0 });
        let hello = runs
            .iter()
            .find(|r| r["text"] == "Hello World")
            .expect("trecho");
        assert_eq!(hello["refusal"], "fontNotEmbedded");
        assert!(hello["background"]["r"].as_f64().unwrap() > 0.9);
        let (resp, _) = handle(&mut doc, Request::TextRuns { page: 9 }, vec![]);
        assert!(matches!(resp, Response::Error { .. }));
    }

    #[test]
    fn debug_of_a_request_never_shows_the_password() {
        let req = Request::Unlock {
            password: Password::from("segredo-46"),
        };
        assert!(!format!("{req:?}").contains("segredo"));
        let add = Request::AddSource {
            password: Password::from("segredo-46"),
        };
        assert!(!format!("{add:?}").contains("segredo"));
        // No quadro a senha vai (o outro lado precisa dela) e volta igual.
        let bytes = frame(&req, &[]);
        assert_eq!(read(&bytes, 0).unwrap().unwrap().0, req);
    }

    #[test]
    fn locked_pdf_waits_for_the_password_and_keeps_it() {
        let mut doc = State::default();
        let code = |r: (Response, Vec<u8>)| match r.0 {
            Response::Error { code } => code,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            code(handle(&mut doc, Request::Open, protected_pdf())),
            "encrypted"
        );
        assert_eq!(code(handle(&mut doc, Request::Meta, vec![])), "notOpen");
        let unlock = |p: &str| Request::Unlock {
            password: Password::from(p),
        };
        assert_eq!(
            code(handle(&mut doc, unlock("errada"), vec![])),
            "wrongPassword"
        );
        // Cada tentativa parte dos bytes guardados (R3).
        let Response::Meta { protection, .. } = handle(&mut doc, unlock("abrir"), vec![]).0 else {
            panic!("abre");
        };
        let protection = protection.expect("protegido");
        assert_eq!(protection.algorithm, "aes-256");
        assert!(!protection.owner && !protection.permissions.annotate);
        // Só como usuário: anotar não é permitido (R8).
        assert_eq!(
            edit(
                &mut doc,
                r#"[{"op":"cover","page":0,"rect":{"x":0,"y":0,"w":5,"h":5},"color":{"r":0,"g":0,"b":0}}]"#
            ),
            Response::Error {
                code: "permModify".into()
            }
        );
        // A de abertura não libera as permissões (R9).
        assert_eq!(code(handle(&mut doc, unlock("abrir"), vec![])), "notOwner");
        let Response::Meta { protection, .. } = handle(&mut doc, unlock("dono"), vec![]).0 else {
            panic!("dono");
        };
        assert!(protection.unwrap().owner);
        // Editado com a senha guardada: a edição reabre cifrada.
        assert!(matches!(
            edit(
                &mut doc,
                r#"[{"op":"cover","page":0,"rect":{"x":0,"y":0,"w":5,"h":5},"color":{"r":0,"g":0,"b":0}}]"#
            ),
            Response::Meta { .. }
        ));
        let (resp, bytes) = handle(
            &mut doc,
            Request::Bytes {
                protect: Protect::Keep,
            },
            vec![],
        );
        assert_eq!(resp, Response::Bytes);
        assert_eq!(Document::open(bytes.clone()).err(), Some(Error::Encrypted));
        assert!(Document::open_with_password(bytes, &Password::from("abrir")).is_ok());
        // Sem proteção na cópia, liberado como dono (R18).
        let (resp, plain) = handle(
            &mut doc,
            Request::Bytes {
                protect: Protect::None,
            },
            vec![],
        );
        assert_eq!(resp, Response::Bytes);
        assert!(Document::open(plain).unwrap().protection().is_none());
        // Fonte cifrada sem senha pede; com, entra (R20).
        assert_eq!(
            code(handle(
                &mut doc,
                Request::AddSource {
                    password: Password::default()
                },
                protected_pdf()
            )),
            "encrypted"
        );
        let (resp, _) = handle(
            &mut doc,
            Request::AddSource {
                password: Password::from("dono"),
            },
            protected_pdf(),
        );
        assert_eq!(resp, Response::Json);
    }
}
