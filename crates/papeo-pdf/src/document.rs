//! `Document`: o PDF aberto e as operações por página.

use crate::error::Error;
use crate::extract::{page_glyphs, MAX_GLYPHS};
use crate::outline::{self, Link, Named, OutlineItem, PageIds};
use crate::protection::{self, Password, Perm, Protection};
use crate::search::{find_in_text, Hit, Query};
use crate::text::{build_page_text, PageText};
use hayro::hayro_interpret::{InterpreterCache, InterpreterSettings};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use zeroize::Zeroizing;

/// Arquivo acima disso não abre (spec 36 R14).
pub const MAX_BYTES: usize = 500 * 1024 * 1024;
/// Imagem acima disso não é desenhada: 40 megapixels são 160 MB de RGBA.
pub const MAX_PIXELS: u64 = 40_000_000;
/// O cabeçalho `%PDF-` deve aparecer nos primeiros bytes (a especificação
/// permite lixo antes dele; o limite de 1024 é o que os leitores usam).
const HEADER_WINDOW: usize = 1024;

/// Imagem de uma página: RGBA de 8 bits, linha a linha, opaca (fundo branco).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Abre no `hayro`; `PasswordProtected` vira `locked` (sem senha:
/// `Encrypted`; com senha: `WrongPassword`).
fn hayro_open(bytes: Arc<Vec<u8>>, password: &str, locked: Error) -> Result<Pdf, Error> {
    match Pdf::new_with_password(bytes, password) {
        Ok(pdf) => Ok(pdf),
        Err(LoadPdfError::Decryption(e)) => Err(match e {
            hayro::hayro_syntax::DecryptionError::PasswordProtected => locked,
            hayro::hayro_syntax::DecryptionError::UnsupportedAlgorithm => {
                Error::EncryptedUnsupported
            }
            other => Error::Corrupt(format!("encryption: {other:?}")),
        }),
        Err(LoadPdfError::Invalid) => Err(Error::Corrupt("invalid PDF structure".into())),
    }
}

/// Páginas lidas por cada `Pdf` temporário da busca em todo o documento.
const SEARCH_BATCH: usize = 50;

/// O que a edição (spec 37) precisa saber de uma página.
pub(crate) struct PageGeometry {
    /// Objeto da página no arquivo (número, geração).
    pub(crate) id: Option<(u32, i32)>,
    /// Transformação do espaço do PDF para o da tela (pontos, origem no
    /// topo, com `/Rotate` e a caixa de recorte), a mesma do desenho e da
    /// camada de texto.
    pub(crate) to_display: [f64; 6],
    /// Largura e altura na tela, em pontos.
    pub(crate) size: (f32, f32),
}

/// Teto da contagem de `q` sem `Q` no conteúdo de uma página.
const MAX_UNBALANCED: usize = 1_000;

/// PDF aberto. Guarda o arquivo, o que o hayro retém das páginas já lidas
/// (conteúdo decodificado, fontes) e, lidos na primeira vez que o sumário ou
/// um link precisam, o sumário e os índices de destinos. A busca em todas as
/// páginas não passa por aqui: usa um `Pdf` próprio, descartado a cada
/// `SEARCH_BATCH` páginas.
pub struct Document {
    pdf: Pdf,
    page_ids: OnceLock<PageIds>,
    named: OnceLock<Named>,
    outline: OnceLock<Vec<OutlineItem>>,
    /// Senha com que foi aberto (vazia: sem senha). Reabre o editado e
    /// alimenta o `lopdf` na gravação (spec 46).
    password: Password,
    /// Proteção do arquivo cifrado (`None`: sem `/Encrypt`).
    protection: Option<Protection>,
    /// O arquivo como foi aberto (no cifrado, os bytes cifrados, mesmo
    /// quando o `hayro` recebeu uma cópia decifrada): a gravação parte dele.
    file: Arc<Vec<u8>>,
    /// Senha que o `hayro` recebeu (a busca reabre o `Pdf` com ela).
    hayro_key: Zeroizing<String>,
}

impl Document {
    /// Abre um PDF da memória. Nunca altera os bytes nem acessa a rede.
    pub fn open(bytes: Vec<u8>) -> Result<Document, Error> {
        Self::open_with_limit(bytes, MAX_BYTES)
    }

    /// `open` com a senha de abertura ou de dono (spec 46). Senha vazia é o
    /// mesmo que `open`. Erros novos: `WrongPassword`, `EncryptedUnsupported`.
    pub fn open_with_password(bytes: Vec<u8>, password: &Password) -> Result<Document, Error> {
        Self::open_shared(Arc::new(bytes), password)
    }

    /// `open_with_password` sem copiar os bytes (o trabalhador guarda o
    /// arquivo que pede senha e tenta de novo a cada senha, R3).
    pub fn open_shared(bytes: Arc<Vec<u8>>, password: &Password) -> Result<Document, Error> {
        Self::open_data(bytes, MAX_BYTES, password)
    }

    /// `open` com limite de tamanho próprio (os testes usam um pequeno).
    pub(crate) fn open_with_limit(bytes: Vec<u8>, max_bytes: usize) -> Result<Document, Error> {
        Self::open_data(Arc::new(bytes), max_bytes, &Password::default())
    }

    fn open_data(
        bytes: Arc<Vec<u8>>,
        max_bytes: usize,
        password: &Password,
    ) -> Result<Document, Error> {
        if bytes.len() > max_bytes {
            return Err(Error::TooLarge);
        }
        let head = &bytes[..bytes.len().min(HEADER_WINDOW)];
        if !head.windows(5).any(|w| w == b"%PDF-") {
            return Err(Error::NotPdf);
        }
        // Leitura barata do último trailer; com `startxref` errado ela não acha
        // o `/Encrypt`, e quem decide é o `lopdf`, que refaz a tabela xref.
        let declared = protection::declares_encryption(&bytes);
        let unlocked = if password.is_empty() {
            None
        } else {
            match protection::unlock(&bytes, password.as_str()) {
                Ok(u) => Some(u),
                Err(e)
                    if declared
                        || matches!(e, Error::WrongPassword | Error::EncryptedUnsupported) =>
                {
                    return Err(e)
                }
                // O `lopdf` também não vê cifra: abre como PDF comum.
                Err(_) => None,
            }
        };
        let Some(unlocked) = unlocked else {
            // Sem a leitura barata, o `lopdf` confere (só se o arquivo cita
            // `/Encrypt`, para não ler todo PDF duas vezes).
            let seen = || {
                if protection::mentions_encryption(&bytes) {
                    protection::lopdf_sees(&bytes)
                } else {
                    protection::Seen::Plain
                }
            };
            let pdf = match hayro_open(bytes.clone(), "", Error::Encrypted) {
                Ok(pdf) => pdf,
                // O `hayro` não refaz a tabela de um PDF que pede senha:
                // pede a senha em vez de dizer "corrompido".
                Err(Error::Corrupt(_))
                    if !declared && seen() == protection::Seen::NeedsPassword =>
                {
                    return Err(Error::Encrypted)
                }
                Err(e) => return Err(e),
            };
            let encrypted = declared || seen() != protection::Seen::Plain;
            let protection = encrypted.then(|| protection::inspect_open(&bytes));
            return Self::with(
                pdf,
                Password::default(),
                protection,
                bytes,
                Zeroizing::default(),
            );
        };
        let (pdf, key) = match unlocked.key {
            protection::Key::Password(text) => (
                hayro_open(bytes.clone(), &text, Error::WrongPassword)?,
                text,
            ),
            protection::Key::Plain(plain) => (
                hayro_open(Arc::new(plain), "", Error::WrongPassword)?,
                Zeroizing::default(),
            ),
        };
        Self::with(pdf, password.clone(), Some(unlocked.protection), bytes, key)
    }

    fn with(
        pdf: Pdf,
        password: Password,
        protection: Option<Protection>,
        file: Arc<Vec<u8>>,
        hayro_key: Zeroizing<String>,
    ) -> Result<Document, Error> {
        if pdf.pages().is_empty() {
            return Err(Error::NoPage);
        }
        Ok(Document {
            pdf,
            page_ids: OnceLock::new(),
            named: OnceLock::new(),
            outline: OnceLock::new(),
            password,
            protection,
            file,
            hayro_key,
        })
    }

    /// Abre `bytes` (um arquivo montado a partir deste) com a mesma senha:
    /// a gravação mantém a proteção (spec 46 R11, R13).
    pub fn reopen(&self, bytes: Vec<u8>) -> Result<Document, Error> {
        Self::open_with_password(bytes, &self.password)
    }

    /// Proteção do arquivo (algoritmo, permissões, se a senha é a de dono).
    /// Nunca a senha.
    pub fn protection(&self) -> Option<&Protection> {
        self.protection.as_ref()
    }

    /// A ação é permitida pelo `/P` (sem proteção, tudo é; spec 46 R8).
    pub fn allows(&self, perm: Perm) -> bool {
        self.protection.as_ref().is_none_or(|p| p.allows(perm))
    }

    /// Senha com que foi aberto (vazia: sem senha).
    pub(crate) fn password(&self) -> &Password {
        &self.password
    }

    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// O documento declara assinatura digital (`/AcroForm /SigFlags`, bit
    /// 1): alterar invalida a assinatura (spec 37 R8).
    pub fn is_signed(&self) -> bool {
        use hayro::hayro_syntax::object::Dict;
        let xref = self.pdf.xref();
        xref.get::<Dict<'_>>(xref.root_id())
            .and_then(|root| root.get::<Dict<'_>>("AcroForm"))
            .and_then(|form| form.get::<i32>("SigFlags"))
            .is_some_and(|flags| flags & 1 != 0)
    }

    /// O documento tem formulário (`/AcroForm /Fields` com algum campo):
    /// a interface oferece achatar (spec 37 R16).
    pub fn has_form(&self) -> bool {
        use hayro::hayro_syntax::object::{Array, Dict};
        let xref = self.pdf.xref();
        xref.get::<Dict<'_>>(xref.root_id())
            .and_then(|root| root.get::<Dict<'_>>("AcroForm"))
            .and_then(|form| form.get::<Array<'_>>("Fields"))
            .is_some_and(|fields| fields.raw_iter().next().is_some())
    }

    /// Bytes do arquivo como foi aberto (a gravação da spec 37 parte deles;
    /// no PDF cifrado, os bytes cifrados).
    pub fn bytes(&self) -> &[u8] {
        self.file.as_slice()
    }

    /// Os bytes do arquivo sem cópia.
    pub fn shared_bytes(&self) -> Arc<Vec<u8>> {
        self.file.clone()
    }

    /// Geometria de cada página, para a edição.
    pub(crate) fn page_geometry(&self) -> Vec<PageGeometry> {
        self.pdf
            .pages()
            .iter()
            .map(|p| PageGeometry {
                id: p.raw().obj_id().map(|o| (o.obj_number, o.gen_number)),
                to_display: p.initial_transform(true).as_coeffs(),
                size: p.render_dimensions(),
            })
            .collect()
    }

    /// Anotações da página para o painel e a seleção (spec 37 R11, R13).
    pub fn annotations(&self, i: usize) -> Result<Vec<crate::PageAnnotation>, Error> {
        Ok(crate::annots::page_annotations(&self.pdf, self.page(i)?))
    }

    /// Campos de formulário com widget na página (spec 37 R14).
    pub fn fields(&self, i: usize) -> Result<Vec<crate::FormField>, Error> {
        Ok(crate::forms::page_fields(&self.pdf, self.page(i)?))
    }

    /// Quantos `q` o conteúdo da página deixa sem o `Q` correspondente (até
    /// `MAX_UNBALANCED`): a edição fecha todos antes de desenhar o que
    /// acrescenta.
    pub(crate) fn unbalanced_saves(&self, i: usize) -> Result<usize, Error> {
        let mut ops = self.page(i)?.operations();
        let mut depth = 0usize;
        while let Some(op) = ops.next() {
            match &**op.operator {
                b"q" => depth = (depth + 1).min(MAX_UNBALANCED),
                b"Q" => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        Ok(depth)
    }

    /// Entradas de `/Annots` da página, sem resolver as referências (uma
    /// entrada que não resolve também conta).
    pub(crate) fn annotation_count(&self, i: usize) -> Result<usize, Error> {
        use hayro::hayro_syntax::object::Array;
        Ok(self
            .page(i)?
            .raw()
            .get::<Array<'_>>("Annots")
            .map_or(0, |a| a.raw_iter().count()))
    }

    fn page(&self, i: usize) -> Result<&Page<'_>, Error> {
        self.pdf.pages().get(i).ok_or(Error::PageOutOfRange(i))
    }

    /// Largura e altura da página em pontos (1/72 de polegada), já com a
    /// rotação (`/Rotate`).
    pub fn page_size(&self, i: usize) -> Result<(f32, f32), Error> {
        Ok(self.page(i)?.render_dimensions())
    }

    /// Desenha a página em `scale` pixels por ponto, sobre fundo branco.
    /// Acima de `MAX_PIXELS` (ou de 65 535 pixels de lado) devolve
    /// `Error::TooLarge`.
    pub fn render(&self, i: usize, scale: f32) -> Result<Rendered, Error> {
        let pixmap = self.pixmap(i, scale)?;
        let (width, height) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
        // A imagem é opaca: premultiplicado e direto são iguais, e o buffer
        // sai sem cópia.
        Ok(Rendered {
            width,
            height,
            rgba: pixmap.take_rgba8(ImageAlphaType::AlphaPremultiplied),
        })
    }

    /// Como `render`, em PNG RGB com compressão rápida (a imagem é opaca).
    pub fn render_png(&self, i: usize, scale: f32) -> Result<Vec<u8>, Error> {
        let pixmap = self.pixmap(i, scale)?;
        let rgb: Vec<u8> = pixmap
            .data_as_u8_slice()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(
            &mut out,
            u32::from(pixmap.width()),
            u32::from(pixmap.height()),
        );
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        enc.set_filter(png::Filter::Sub);
        let mut writer = enc
            .write_header()
            .map_err(|e| Error::Corrupt(format!("png: {e}")))?;
        writer
            .write_image_data(&rgb)
            .map_err(|e| Error::Corrupt(format!("png: {e}")))?;
        writer
            .finish()
            .map_err(|e| Error::Corrupt(format!("png: {e}")))?;
        Ok(out)
    }

    fn pixmap(&self, i: usize, scale: f32) -> Result<hayro::vello_cpu::Pixmap, Error> {
        let page = self.page(i)?;
        if !scale.is_finite() || scale <= 0.0 {
            return Err(Error::BadScale);
        }
        let (pw, ph) = page.render_dimensions();
        // O hayro trunca assim para `u16`; a conta é a mesma, em 64 bits.
        let (w, h) = ((pw * scale) as u64, (ph * scale) as u64);
        if w > u64::from(u16::MAX) || h > u64::from(u16::MAX) || w * h > MAX_PIXELS {
            return Err(Error::TooLarge);
        }
        if w == 0 || h == 0 {
            return Err(Error::Corrupt("page without area".into()));
        }
        Ok(render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        ))
    }

    /// Texto da página: palavras com retângulos (pontos, origem no topo) e
    /// linhas em ordem lógica. Texto invisível (OCR) entra; o que fica fora
    /// da página sai.
    pub fn text(&self, i: usize) -> Result<PageText, Error> {
        self.text_with(self.page(i)?, &InterpreterCache::new(), MAX_GLYPHS, None)
    }

    fn text_with<'a>(
        &self,
        page: &'a Page<'a>,
        cache: &InterpreterCache<'a>,
        limit: usize,
        cancel: Option<&AtomicBool>,
    ) -> Result<PageText, Error> {
        let (w, h) = page.render_dimensions();
        Ok(build_page_text(
            page_glyphs(page, cache, limit, cancel),
            w,
            h,
        ))
    }

    /// `text` com teto de glifos e cancelamento próprios (para os testes).
    #[cfg(test)]
    fn text_limited(
        &self,
        i: usize,
        limit: usize,
        cancel: Option<&AtomicBool>,
    ) -> Result<PageText, Error> {
        self.text_with(self.page(i)?, &InterpreterCache::new(), limit, cancel)
    }

    /// Texto simples da página: linhas separadas por `\n`.
    pub fn page_plain_text(&self, i: usize) -> Result<String, Error> {
        Ok(self.text(i)?.plain_text())
    }

    /// Acertos de `query` na página (sem acento nem caixa). Consulta vazia
    /// não acha nada.
    pub fn find_in_page(&self, i: usize, query: &str) -> Result<Vec<Hit>, Error> {
        let Some(q) = Query::new(query) else {
            self.page(i)?;
            return Ok(Vec::new());
        };
        Ok(find_in_text(&self.text(i)?, i, &q))
    }

    /// Busca em todas as páginas, em ordem. Chama `on_page(página, acertos)`
    /// ao terminar cada página (com lista vazia se não houve acerto ou se a
    /// consulta é vazia, para mostrar o progresso). Confere `cancel` antes de
    /// cada página e durante a leitura dela, e devolve `false` se parou por
    /// ela, `true` se chegou ao fim. Lê as páginas por um `Pdf` próprio,
    /// recriado a cada `SEARCH_BATCH` páginas, para não reter o documento
    /// inteiro na memória (R17).
    pub fn find_all(
        &self,
        query: &str,
        cancel: &AtomicBool,
        on_page: impl FnMut(usize, Vec<Hit>),
    ) -> bool {
        self.find_range(query, 0..self.page_count(), cancel, on_page)
    }

    /// Como [`find_all`](Self::find_all), só nas páginas de `pages` (cortada
    /// ao fim do documento): a busca em lotes de quem não pode esperar o
    /// documento inteiro (o trabalhador do app, um pedido por vez).
    pub fn find_range(
        &self,
        query: &str,
        pages: std::ops::Range<usize>,
        cancel: &AtomicBool,
        mut on_page: impl FnMut(usize, Vec<Hit>),
    ) -> bool {
        let count = pages.end.min(self.page_count());
        let query = Query::new(query);
        let mut start = pages.start;
        while start < count {
            let end = (start + SEARCH_BATCH).min(count);
            // Sem consulta (ou sem conseguir reabrir) não há o que ler.
            let pdf = query.as_ref().and_then(|_| {
                Pdf::new_with_password(self.pdf.data().clone(), &self.hayro_key).ok()
            });
            let pages = pdf.as_ref().map(|p| p.pages());
            let cache = InterpreterCache::new();
            for i in start..end {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                let hits = match (&query, pages.and_then(|p| p.get(i))) {
                    (Some(q), Some(page)) => {
                        let text = self.text_with(page, &cache, MAX_GLYPHS, Some(cancel));
                        if cancel.load(Ordering::Relaxed) {
                            return false; // a leitura foi interrompida
                        }
                        text.map(|t| find_in_text(&t, i, q)).unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                on_page(i, hits);
            }
            start = end;
        }
        true
    }

    fn ids(&self) -> &PageIds {
        self.page_ids.get_or_init(|| outline::page_ids(&self.pdf))
    }

    fn named(&self) -> &Named {
        self.named
            .get_or_init(|| outline::named_dests(&self.pdf, self.ids()))
    }

    /// Sumário (marcadores), lido uma vez. Vazio se o PDF não tiver.
    pub fn outline(&self) -> &[OutlineItem] {
        self.outline
            .get_or_init(|| outline::outline(&self.pdf, self.ids(), self.named()))
    }

    /// Links da página: anotações `/Link` para outra página ou endereço.
    pub fn links(&self, i: usize) -> Result<Vec<Link>, Error> {
        Ok(outline::page_links(self.page(i)?, self.ids(), self.named()))
    }
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
pub(crate) mod common;

#[cfg(test)]
mod tests {
    use super::*;

    fn many_glyphs(n: usize) -> Document {
        let text = "A".repeat(n);
        let content = format!("BT /F1 4 Tf 10 100 Td ({text}) Tj ET\n");
        let pdf = common::build(
            &[
                common::obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
                common::obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
                common::obj(
                    3,
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2000 200] /Contents 4 0 R \
                     /Resources << /Font << /F1 5 0 R >> >> >>",
                ),
                common::stream(4, &content),
                common::obj(5, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
            ],
            "",
        );
        Document::open(pdf).unwrap()
    }

    #[test]
    fn size_limit_is_checked_before_parsing() {
        let sample = common::sample();
        assert_eq!(
            Document::open_with_limit(sample.clone(), sample.len() - 1).err(),
            Some(Error::TooLarge)
        );
        assert!(Document::open_with_limit(sample.clone(), sample.len()).is_ok());
        assert_eq!(MAX_BYTES, 500 * 1024 * 1024);
    }

    #[test]
    fn glyph_cap_stops_collection() {
        let d = many_glyphs(300);
        let all = d.text_limited(0, usize::MAX, None).unwrap();
        assert_eq!(all.plain_text().chars().filter(|c| *c == 'A').count(), 300);
        let capped = d.text_limited(0, 100, None).unwrap();
        assert_eq!(
            capped.plain_text().chars().filter(|c| *c == 'A').count(),
            100
        );
        assert_eq!(d.text_limited(0, 0, None).unwrap(), PageText::default());
    }

    #[test]
    fn collection_stops_when_cancelled() {
        let d = many_glyphs(300);
        let cancelled = AtomicBool::new(true);
        let t = d.text_limited(0, usize::MAX, Some(&cancelled)).unwrap();
        assert_eq!(t, PageText::default());
        let live = AtomicBool::new(false);
        let t = d.text_limited(0, usize::MAX, Some(&live)).unwrap();
        assert!(!t.words.is_empty());
    }

    #[test]
    fn find_all_with_an_empty_query_still_reports_every_page() {
        let d = Document::open(common::sample()).unwrap();
        let mut pages = Vec::new();
        let done = d.find_all("", &AtomicBool::new(false), |p, h| {
            assert!(h.is_empty());
            pages.push(p);
        });
        assert!(done);
        assert_eq!(pages, [0, 1, 2]);
    }
}
