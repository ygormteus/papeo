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
//! do PDF em `Open` e o PNG em `Png`. Os limites ([`MAX_HEADER`] e o do
//! payload, por sentido) são conferidos antes de alocar. `stdout` carrega só
//! quadros: nada mais é impresso nele. O trabalhador não abre arquivos nem
//! usa a rede: só recebe os bytes do app.

use papeo_pdf::{Document, Error};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

/// Primeiro argumento que faz o executável virar trabalhador.
pub const WORKER_ARG: &str = "--pdf-worker";

/// Cabeçalho JSON: pedidos e respostas são pequenos.
pub const MAX_HEADER: usize = 1 << 20;
/// Payload do app para o trabalhador: o PDF (até 500 MB) com folga.
pub const MAX_REQUEST_PAYLOAD: usize = papeo_pdf::MAX_BYTES + (16 << 20);
/// Payload do trabalhador para o app: um PNG de até 40 megapixels em RGB
/// (120 MB, no pior caso sem compressão).
pub const MAX_RESPONSE_PAYLOAD: usize = 160 << 20;

/// Pedido do app. Novos pedidos entram aqui (texto, busca…, spec 36
/// tarefa 3); o `op` fica no JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    /// Payload: os bytes do PDF. Resposta: [`Response::Meta`].
    Open,
    /// Contagem e tamanhos das páginas (pontos, já com `/Rotate`).
    Meta,
    /// Página (base 0) em PNG, `scale` pixels por ponto. Resposta:
    /// [`Response::Png`] com o PNG no payload.
    RenderPng { page: usize, scale: f32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Response {
    Meta {
        pages: Vec<(f32, f32)>,
    },
    Png,
    /// Código para o app: `notPdf`, `encrypted`, `tooLarge`, `corrupt`,
    /// `notOpen`, `pageOutOfRange`, `badScale`.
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
    let header = serde_json::to_vec(header).map_err(|e| FrameError::BadHeader(e.to_string()))?;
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
    let mut header = vec![0u8; hlen];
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
        Ok(pages) => (Response::Meta { pages }, Vec::new()),
        Err(e) => error(error_code(&e)),
    }
}

/// Um pedido sobre o estado do trabalhador (o documento aberto, se houver).
pub fn handle(
    doc: &mut Option<Document>,
    request: Request,
    payload: Vec<u8>,
) -> (Response, Vec<u8>) {
    match request {
        Request::Open => match Document::open(payload) {
            Ok(opened) => {
                let reply = meta(&opened);
                *doc = Some(opened);
                reply
            }
            Err(e) => error(error_code(&e)),
        },
        Request::Meta => match doc {
            Some(doc) => meta(doc),
            None => error("notOpen"),
        },
        Request::RenderPng { page, scale } => match doc {
            Some(doc) => match doc.render_png(page, scale) {
                Ok(png) => (Response::Png, png),
                Err(e) => error(error_code(&e)),
            },
            None => error("notOpen"),
        },
    }
}

/// Laço do trabalhador: devolve o código de saída do processo. Fim da
/// entrada (o app fechou o pipe ou morreu) encerra sem erro.
pub fn run() -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = io::BufReader::new(stdin.lock());
    let mut output = io::BufWriter::new(stdout.lock());
    let mut doc: Option<Document> = None;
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

/// PDF de uma página (200x300 pontos, com texto) para os testes e o
/// autoteste.
#[cfg(any(test, feature = "selftest"))]
pub fn sample_pdf() -> Vec<u8> {
    let content = "BT /F1 24 Tf 20 250 Td (Hello World) Tj ET\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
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
        let mut doc = None;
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
                pages: vec![(200.0, 300.0)]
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

    #[test]
    fn handle_open_errors_are_codes() {
        let mut doc = None;
        for (bytes, code) in [
            (b"hello".to_vec(), "notPdf"),
            (b"%PDF-1.7\ngarbage".to_vec(), "corrupt"),
        ] {
            assert_eq!(
                handle(&mut doc, Request::Open, bytes).0,
                Response::Error { code: code.into() }
            );
            assert!(doc.is_none());
        }
    }
}
