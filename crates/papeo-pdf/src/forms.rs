//! Campos de formulário de uma página (spec 37 R14): o que a interface
//! mostra como controle editável. Lido pelo `hayro` no documento mostrado
//! (o editado, se houver), a partir dos widgets da `/Annots` da página,
//! subindo a hierarquia (`/Parent`) para o nome completo e os atributos
//! herdados.
//!
//! O campo é identificado pelo nome completo (os `/T` unidos por ponto), o
//! mesmo que a operação `SetField` usa: campos com o mesmo nome mudam
//! juntos (R15).

use crate::annots::bounds;
use crate::edit::{Rgb, SIZE_RANGE};
use crate::outline::decode_text_string;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, Rect as PdfRect};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Point as KPoint;
use serde::Serialize;

/// Entradas de `/Annots` lidas por página (o mesmo teto das anotações).
const MAX_ANNOTS: usize = 10_000;
/// Níveis da hierarquia de campos subidos a partir do widget.
pub(crate) const MAX_DEPTH: usize = 32;
/// Caracteres de um valor e de um nome.
const MAX_VALUE: usize = 10_000;
pub(crate) const MAX_NAME: usize = 1_000;
/// Opções de uma lista lidas.
const MAX_OPTIONS: usize = 2_000;
/// Caracteres somados por página (valores, nomes, opções).
const MAX_PAGE_TEXT: usize = 400_000;

/// Bits de `/Ff` (PDF 32000-1, tabelas 221, 226, 228, 230).
pub(crate) mod flag {
    pub const READ_ONLY: i64 = 1;
    pub const REQUIRED: i64 = 1 << 1;
    pub const MULTILINE: i64 = 1 << 12;
    pub const PASSWORD: i64 = 1 << 13;
    pub const NO_TOGGLE_TO_OFF: i64 = 1 << 14;
    pub const RADIO: i64 = 1 << 15;
    pub const PUSHBUTTON: i64 = 1 << 16;
    pub const COMBO: i64 = 1 << 17;
    pub const EDIT: i64 = 1 << 18;
    pub const FILE_SELECT: i64 = 1 << 20;
    pub const MULTI_SELECT: i64 = 1 << 21;
    pub const COMB: i64 = 1 << 24;
}

/// Tipo do controle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    Text,
    Check,
    Radio,
    Combo,
    List,
}

/// Uma opção de lista: valor de exportação e texto mostrado.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
}

/// Um widget do campo nesta página.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldWidget {
    /// Posição na `/Annots` bruta.
    pub index: usize,
    /// `[x0, y0, x1, y1]` na tela.
    pub rect: [f32; 4],
    /// Estado ligado (caixa e opção): o nome em `/AP /N` além de `Off`.
    pub on: Option<String>,
    /// Giro do conteúdo (`/MK /R`), em graus.
    pub rotation: i32,
}

/// Um campo com widgets na página.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormField {
    /// Nome completo.
    pub name: String,
    pub kind: FieldKind,
    pub read_only: bool,
    pub required: bool,
    pub multiline: bool,
    pub password: bool,
    pub comb: bool,
    /// Suspensa que aceita texto livre.
    pub editable: bool,
    pub multi_select: bool,
    /// Opção que não pode ser desligada clicando de novo.
    pub no_toggle_off: bool,
    pub max_len: Option<u32>,
    /// Texto (campo de texto e suspensa).
    pub text: String,
    /// Valores escolhidos (listas).
    pub values: Vec<String>,
    /// Estado ligado (caixa e opção); `None` desligado.
    pub state: Option<String>,
    pub options: Vec<FieldOption>,
    /// Corpo do `/DA`; 0 ajusta ao campo.
    pub size: f32,
    pub color: Option<Rgb>,
    /// `/Q`: 0 esquerda, 1 centro, 2 direita.
    pub align: u8,
    pub widgets: Vec<FieldWidget>,
}

/// Atributo herdável: o primeiro da cadeia widget → campo → pais.
macro_rules! inherited {
    ($chain:expr, $t:ty, $key:expr) => {
        $chain.iter().find_map(|d| d.get::<$t>($key))
    };
}

/// Cadeia do widget até a raiz (o widget primeiro), com teto de níveis e
/// sem repetir objeto.
fn chain<'a>(widget: Dict<'a>) -> Vec<Dict<'a>> {
    let mut out = vec![widget];
    let mut seen: Vec<_> = out[0].obj_id().into_iter().collect();
    while out.len() < MAX_DEPTH {
        let Some(parent) = out[out.len() - 1].get::<Dict<'_>>("Parent") else {
            break;
        };
        if let Some(id) = parent.obj_id() {
            if seen.contains(&id) {
                break;
            }
            seen.push(id);
        }
        out.push(parent);
    }
    out
}

/// Nome completo: os `/T` da raiz até o campo, unidos por ponto.
fn full_name(chain: &[Dict<'_>]) -> Option<String> {
    let parts: Vec<String> = chain
        .iter()
        .rev()
        .filter_map(|d| {
            // Corta antes de decodificar: um `/T` enorme não custa a cada widget.
            d.get::<hayro::hayro_syntax::object::String<'_>>("T")
                .map(|s| {
                    let b = s.as_bytes();
                    decode_text_string(&b[..b.len().min(MAX_NAME * 4 + 4)])
                })
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    let name = parts.join(".");
    (name.chars().count() <= MAX_NAME).then_some(name)
}

/// Corpo e cor do `/DA` (`/Fonte 12 Tf 0 g`); corpo 0 é automático.
pub(crate) fn parse_da(da: &[u8]) -> (f32, Option<Rgb>) {
    let da = String::from_utf8_lossy(da);
    let words: Vec<&str> = da.split_whitespace().collect();
    let num = |i: Option<usize>| -> Option<f32> {
        let v = words.get(i?)?.parse::<f32>().ok()?;
        v.is_finite().then_some(v)
    };
    let size = words
        .iter()
        .position(|w| *w == "Tf")
        .and_then(|at| num(at.checked_sub(1)))
        .map_or(0.0, |s| {
            if s <= 0.0 {
                0.0
            } else {
                s.clamp(*SIZE_RANGE.start(), *SIZE_RANGE.end())
            }
        });
    let c = |i: Option<usize>| num(i).map(|v| v.clamp(0.0, 1.0));
    let color = words
        .iter()
        .rposition(|w| matches!(*w, "g" | "rg" | "k"))
        .and_then(|at| match words[at] {
            "g" => c(at.checked_sub(1)).map(|g| Rgb { r: g, g, b: g }),
            "rg" => Some(Rgb {
                r: c(at.checked_sub(3))?,
                g: c(at.checked_sub(2))?,
                b: c(at.checked_sub(1))?,
            }),
            _ => {
                let k = c(at.checked_sub(1))?;
                Some(Rgb {
                    r: (1.0 - c(at.checked_sub(4))?) * (1.0 - k),
                    g: (1.0 - c(at.checked_sub(3))?) * (1.0 - k),
                    b: (1.0 - c(at.checked_sub(2))?) * (1.0 - k),
                })
            }
        });
    (size, color)
}

/// Estado ligado do widget: o primeiro nome em `/AP /N` além de `Off`.
fn on_state(widget: &Dict<'_>) -> Option<String> {
    let ap = widget.get::<Dict<'_>>("AP")?;
    // Só `/N`, como a gravação (que confere o estado ali).
    ap.get::<Dict<'_>>("N")?
        .keys()
        .map(|n| n.as_str().to_string())
        .find(|n| n != "Off")
}

/// Texto de um valor (`/V`, `/Opt`…): string, ou nome.
fn text_of(o: &Object<'_>, max: usize) -> Option<String> {
    match o {
        Object::String(s) => {
            let b = s.as_bytes();
            let b = &b[..b.len().min(max.saturating_mul(4).saturating_add(4))];
            Some(decode_text_string(b).chars().take(max).collect())
        }
        Object::Name(n) => Some(n.as_str().chars().take(max).collect()),
        _ => None,
    }
}

fn options(chain: &[Dict<'_>], budget: &mut usize) -> Vec<FieldOption> {
    let Some(opt) = inherited!(chain, Array<'_>, "Opt") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for o in opt.iter::<Object<'_>>().take(MAX_OPTIONS) {
        let (value, label) = match &o {
            Object::Array(pair) => {
                let mut it = pair.iter::<Object<'_>>();
                let value = it.next().and_then(|v| text_of(&v, MAX_VALUE));
                let label = it.next().and_then(|v| text_of(&v, MAX_VALUE));
                match (value, label) {
                    (Some(v), Some(l)) => (v, l),
                    (Some(v), None) => (v.clone(), v),
                    _ => continue,
                }
            }
            other => match text_of(other, MAX_VALUE) {
                Some(v) => (v.clone(), v),
                None => continue,
            },
        };
        let cost = value.chars().count() + label.chars().count();
        if cost > *budget {
            break;
        }
        *budget -= cost;
        out.push(FieldOption { value, label });
    }
    out
}

/// Campos com widget na página, na ordem da `/Annots` (a ordem do Tab).
pub(crate) fn page_fields(pdf: &Pdf, page: &Page<'_>) -> Vec<FormField> {
    let Some(annots) = page.raw().get::<Array<'_>>("Annots") else {
        return Vec::new();
    };
    let form = pdf
        .xref()
        .get::<Dict<'_>>(pdf.xref().root_id())
        .and_then(|root| root.get::<Dict<'_>>("AcroForm"));
    let Some(form) = form else {
        return Vec::new();
    };
    let t = page.initial_transform(true).to_kurbo();
    let mut budget = MAX_PAGE_TEXT;
    let mut out: Vec<FormField> = Vec::new();
    for (index, entry) in annots.raw_iter().take(MAX_ANNOTS).enumerate() {
        let widget = match entry {
            MaybeRef::Ref(r) => pdf.xref().get::<Dict<'_>>(r.into()),
            MaybeRef::NotRef(Object::Dict(d)) => Some(d),
            MaybeRef::NotRef(_) => None,
        };
        let Some(widget) = widget else { continue };
        if widget
            .get::<Name<'_>>("Subtype")
            .map(|n| n.as_str().to_string())
            .as_deref()
            != Some("Widget")
        {
            continue;
        }
        // Escondido (`/F` 2) ou fora da tela (`/F` 32): não vira controle.
        let f = widget.get::<i64>("F").unwrap_or(0);
        if f & (2 | 32) != 0 {
            continue;
        }
        let Some(r) = widget.get::<PdfRect>("Rect") else {
            continue;
        };
        let Some(rect) = bounds(
            &[
                KPoint::new(r.x0, r.y0),
                KPoint::new(r.x1, r.y0),
                KPoint::new(r.x1, r.y1),
                KPoint::new(r.x0, r.y1),
            ],
            t,
        ) else {
            continue;
        };
        if rect[2] - rect[0] < 1.0 || rect[3] - rect[1] < 1.0 {
            continue;
        }
        let rotation = widget
            .get::<Dict<'_>>("MK")
            .and_then(|mk| mk.get::<i64>("R"))
            .unwrap_or(0)
            .rem_euclid(360) as i32;
        let chain = chain(widget.clone());
        let Some(name) = full_name(&chain) else {
            continue;
        };
        let w = FieldWidget {
            index,
            rect,
            on: on_state(&widget),
            rotation: rotation - rotation % 90,
        };
        if let Some(field) = out.iter_mut().find(|f| f.name == name) {
            field.widgets.push(w);
            continue;
        }
        let Some(field) = read_field(&chain, &form, name, &mut budget) else {
            continue;
        };
        out.push(FormField {
            widgets: vec![w],
            ..field
        });
    }
    out
}

fn read_field(
    chain: &[Dict<'_>],
    form: &Dict<'_>,
    name: String,
    budget: &mut usize,
) -> Option<FormField> {
    let ft = inherited!(chain, Name<'_>, "FT")?.as_str().to_string();
    let ff = inherited!(chain, i64, "Ff").unwrap_or(0);
    let has = |bit: i64| ff & bit != 0;
    let kind = match ft.as_str() {
        "Tx" if !has(flag::FILE_SELECT) => FieldKind::Text,
        "Btn" if has(flag::PUSHBUTTON) => return None,
        "Btn" if has(flag::RADIO) => FieldKind::Radio,
        "Btn" => FieldKind::Check,
        "Ch" if has(flag::COMBO) => FieldKind::Combo,
        "Ch" => FieldKind::List,
        // Assinatura, seleção de arquivo e tipos desconhecidos.
        _ => return None,
    };
    let name_cost = name.chars().count();
    if name_cost > *budget {
        return None;
    }
    *budget -= name_cost;
    let da = chain
        .iter()
        .find_map(|d| d.get::<hayro::hayro_syntax::object::String<'_>>("DA"))
        .or_else(|| form.get::<hayro::hayro_syntax::object::String<'_>>("DA"));
    let (size, color) = da.map_or((0.0, None), |s| parse_da(s.as_bytes()));
    let align = chain
        .iter()
        .find_map(|d| d.get::<i64>("Q"))
        .or_else(|| form.get::<i64>("Q"))
        .unwrap_or(0)
        .clamp(0, 2) as u8;
    let max_len = inherited!(chain, i64, "MaxLen").and_then(|n| u32::try_from(n).ok());
    // `/V` herdado: o do primeiro nível que o tiver.
    let v = chain.iter().find_map(|d| d.get::<Object<'_>>("V"));
    let mut text = String::new();
    let mut values = Vec::new();
    let mut state = None;
    match kind {
        FieldKind::Text | FieldKind::Combo | FieldKind::List => {
            let max = MAX_VALUE.min(*budget);
            match &v {
                Some(Object::Array(a)) => {
                    for o in a.iter::<Object<'_>>().take(MAX_OPTIONS) {
                        if let Some(s) = text_of(&o, max) {
                            values.push(s);
                        }
                    }
                }
                Some(o) => {
                    if let Some(s) = text_of(o, max) {
                        values.push(s);
                    }
                }
                None => {}
            }
            if kind != FieldKind::List {
                text = values.first().cloned().unwrap_or_default();
                // Quebras do arquivo viram `\n`.
                text = text.replace("\r\n", "\n").replace('\r', "\n");
                values.clear();
            }
            let cost =
                text.chars().count() + values.iter().map(|s| s.chars().count()).sum::<usize>();
            *budget = budget.saturating_sub(cost);
        }
        FieldKind::Check | FieldKind::Radio => {
            state = match &v {
                Some(Object::Name(n)) if n.as_str() != "Off" => Some(n.as_str().to_string()),
                Some(_) => None,
                // Sem `/V`: o estado do próprio widget.
                None => chain[0]
                    .get::<Name<'_>>("AS")
                    .map(|n| n.as_str().to_string())
                    .filter(|n| n != "Off"),
            };
        }
    }
    let options = if matches!(kind, FieldKind::Combo | FieldKind::List) {
        options(chain, budget)
    } else {
        Vec::new()
    };
    Some(FormField {
        name,
        kind,
        read_only: has(flag::READ_ONLY),
        required: has(flag::REQUIRED),
        multiline: has(flag::MULTILINE),
        password: has(flag::PASSWORD),
        comb: has(flag::COMB) && max_len.is_some(),
        editable: has(flag::EDIT),
        multi_select: has(flag::MULTI_SELECT),
        no_toggle_off: has(flag::NO_TOGGLE_TO_OFF),
        max_len,
        text,
        values,
        state,
        options,
        size,
        color,
        align,
        widgets: Vec::new(),
    })
}
