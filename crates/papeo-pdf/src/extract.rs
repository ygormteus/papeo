//! Coleta dos glifos de uma página com um `Device` do hayro (spec 36, extração
//! de texto). Nada é desenhado: o interpretador percorre o conteúdo e entrega
//! cada glifo com a matriz final.

use crate::text::Glyph;
use hayro::hayro_interpret::font::{Glyph as FontGlyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{BezPath, Point, Rect};
use std::sync::atomic::{AtomicBool, Ordering};

/// Avanço de um glifo sem largura na fonte, em milésimos do corpo.
const DEFAULT_ADVANCE: f64 = 500.0;
/// Glifos coletados por página, no máximo: um PDF hostil pode desenhar
/// milhões, e cada glifo custa cerca de 50 bytes.
pub(crate) const MAX_GLYPHS: usize = 1_000_000;
/// Substituto de um glifo sem Unicode: mantém posição e retângulo (a seleção
/// e o espaçamento continuam certos), mas a busca nunca o encontra.
const NO_UNICODE: &str = "\u{FFFD}";

struct Collector<'c> {
    glyphs: Vec<Glyph>,
    limit: usize,
    /// Quando ligado, a coleta para (a busca foi cancelada).
    cancel: Option<&'c AtomicBool>,
    /// Marca da última corrida, para ignorar a repetição do traço quando o
    /// modo é preencher e traçar (o interpretador chama duas vezes).
    last: Option<([f64; 6], usize)>,
}

impl<'a> Device<'a> for Collector<'_> {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        if self.glyphs.len() >= self.limit || self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
        {
            return;
        }
        let glyphs = run.glyphs();
        let Some(first) = glyphs.first() else {
            return;
        };
        let key = (first.transform().as_coeffs(), glyphs.len());
        let repeated = self.last == Some(key);
        self.last = Some(key);
        if repeated && matches!(mode, DrawMode::Stroke(_)) {
            return;
        }
        let vertical = matches!(run.writing_mode(), WritingMode::Vertical);
        for g in glyphs {
            if self.glyphs.len() >= self.limit {
                return;
            }
            let t = props.transform * g.transform();
            let advance = match &**g {
                FontGlyph::Outline(o) => o.advance_width().map(f64::from),
                FontGlyph::Type3(t3) => t3.advance_width().map(f64::from),
            }
            .unwrap_or(DEFAULT_ADVANCE);
            let text = g.as_unicode().map(|b| match b {
                BfString::Char(c) => c.to_string(),
                BfString::String(s) => s,
            });
            let text = text
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(NO_UNICODE);
            // Caixa em 1000 unidades por em: largura = avanço, de -200 a 800
            // em y (texto vertical: um em para baixo da origem).
            let (w, y0, y1) = if vertical {
                (1000.0, -1000.0, 0.0)
            } else {
                (advance, -200.0, 800.0)
            };
            let corners = [
                t * Point::new(0.0, y0),
                t * Point::new(w, y0),
                t * Point::new(w, y1),
                t * Point::new(0.0, y1),
            ];
            let min = |f: fn(&Point) -> f64| corners.iter().map(f).fold(f64::MAX, f64::min);
            let max = |f: fn(&Point) -> f64| corners.iter().map(f).fold(f64::MIN, f64::max);
            let origin = t * Point::new(0.0, 0.0);
            let em = t * Point::new(0.0, 1000.0);
            let size = (em - origin).hypot();
            // Horizontal: o avanço aponta para a direita e quase sem subida.
            let along = t * Point::new(1000.0, 0.0) - origin;
            let upright = !vertical && along.x > 0.0 && along.y.abs() < 0.1 * along.x;
            let rect = [
                min(|p| p.x) as f32,
                min(|p| p.y) as f32,
                max(|p| p.x) as f32,
                max(|p| p.y) as f32,
            ];
            let mut glyph = Glyph::new(text, rect, size as f32);
            glyph.upright = upright;
            self.glyphs.push(glyph);
        }
    }
}

/// Até `limit` glifos da página, em pontos e com origem no topo. Com `cancel`
/// ligado a coleta para e o resultado fica parcial.
pub(crate) fn page_glyphs<'a>(
    page: &'a Page<'a>,
    cache: &InterpreterCache<'a>,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> Vec<Glyph> {
    let (w, h) = page.render_dimensions();
    let mut ctx = Context::new(
        page.initial_transform(true).to_kurbo(),
        Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
        cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut device = Collector {
        glyphs: Vec::new(),
        limit,
        cancel,
        last: None,
    };
    interpret_page(page, &mut ctx, &mut device);
    device.glyphs
}
