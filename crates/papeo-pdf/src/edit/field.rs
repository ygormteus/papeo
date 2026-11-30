//! Preencher campos de formulário (spec 37 R15) e achatar (R16), sobre a
//! atualização incremental do `lopdf`.
//!
//! O campo é achado pelo nome completo no `/AcroForm` (todos os campos com
//! esse nome mudam juntos). O valor vai em `/V`; caixa e opção trocam o
//! `/AS` de cada widget; texto, suspensa e lista ganham aparência nova em
//! Helvetica (WinAnsi), com o corpo e a cor do `/DA`, o fundo e a borda do
//! `/MK` e o giro do `/MK /R`.

use super::annot::{self, form, num, rgb_fill, rgb_stroke};
use super::font::{self, ASCENT, LEADING};
use super::{add, object, resolve, EditError, FieldValue, Rgb};
use crate::forms::{flag, parse_da, MAX_DEPTH, MAX_NAME};
use crate::outline::decode_text_string;
use lopdf::{dictionary, Dictionary, IncrementalDocument, Object, ObjectId};
use std::collections::HashSet;
use std::fmt::Write as _;

/// Nós da árvore de campos visitados à procura de um nome.
const MAX_NODES: usize = 200_000;
/// Opções de uma lista consideradas.
pub(crate) const MAX_OPTIONS: usize = 2_000;
/// Filhos (`/Kids`, `/Fields`) lidos por nó.
const MAX_KIDS: usize = 10_000;
/// Casas de um campo em pente.
const MAX_COMB: i64 = 1_000;
/// Nome do recurso de fonte nas aparências.
const FONT: &str = "PapeoHelv";
/// Corpo usado quando o `/DA` pede ajuste automático e o campo tem várias
/// linhas, e os limites do ajuste.
const AUTO_SIZE: f32 = 12.0;
const MIN_SIZE: f32 = 4.0;
/// Fundo da opção escolhida numa lista.
const SELECTED: Rgb = Rgb {
    r: 0.6,
    g: 0.75,
    b: 0.85,
};

/// Um campo terminal com o nome procurado e os widgets dele.
struct Field {
    id: ObjectId,
    widgets: Vec<ObjectId>,
}

/// O que uma lista de operações precisa guardar entre campos.
#[derive(Default)]
pub(super) struct Forms {
    /// Helvetica das aparências (criada uma vez).
    helv: Option<ObjectId>,
    /// O `/XFA` já saiu.
    xfa_dropped: bool,
    /// `/DR` do formulário como objeto (achatar), lido uma vez.
    dr: Option<Option<ObjectId>>,
}

fn dict(inc: &IncrementalDocument, id: ObjectId) -> Option<&Dictionary> {
    object(inc, id).and_then(|o| o.as_dict().ok())
}

fn name_of(o: &Object) -> Option<&[u8]> {
    o.as_name().ok()
}

/// Dicionário do `/AcroForm`, se houver.
fn acroform(inc: &IncrementalDocument) -> Option<&Dictionary> {
    let root = inc
        .get_prev_documents()
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .ok()?;
    let catalog = dict(inc, root)?;
    resolve(inc, catalog.get(b"AcroForm").ok()?)?.as_dict().ok()
}

fn is_widget(d: &Dictionary) -> bool {
    d.get(b"Subtype").ok().and_then(name_of) == Some(b"Widget".as_slice())
}

/// `/T` do nó, cortado antes de decodificar (um `/T` enorme não custa a
/// cada widget).
fn title(d: &Dictionary) -> Option<String> {
    let raw = d.get(b"T").ok()?.as_str().ok()?;
    let cut = &raw[..raw.len().min(MAX_NAME * 4 + 4)];
    Some(decode_text_string(cut))
}

/// Campos terminais com o nome completo `target` (todos, com `None`), com
/// tetos de nós visitados, filhos por nó e tamanho de nome.
fn collect(inc: &IncrementalDocument, target: Option<&str>) -> Vec<(String, Field)> {
    let Some(fields) = acroform(inc)
        .and_then(|f| f.get(b"Fields").ok())
        .and_then(|f| resolve(inc, f))
        .and_then(|f| f.as_array().ok())
    else {
        return Vec::new();
    };
    // Prefixo que ainda pode levar ao nome procurado.
    let leads = |name: &Option<String>| match (name, target) {
        (None, _) | (_, None) => true,
        (Some(n), Some(target)) => {
            target == n
                || target
                    .strip_prefix(n.as_str())
                    .is_some_and(|r| r.starts_with('.'))
        }
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<(ObjectId, Option<String>, usize)> = fields
        .iter()
        .take(MAX_KIDS)
        .rev()
        .filter_map(|f| f.as_reference().ok())
        .map(|id| (id, None, 0))
        .collect();
    let mut pushed = stack.len();
    while let Some((id, prefix, depth)) = stack.pop() {
        if depth > MAX_DEPTH || !seen.insert(id) {
            continue;
        }
        let Some(d) = dict(inc, id) else { continue };
        let name = match (title(d), &prefix) {
            (Some(t), Some(p)) => Some(format!("{p}.{t}")),
            (Some(t), None) => Some(t),
            (None, p) => p.clone(),
        };
        if name.as_ref().is_some_and(|n| n.chars().count() > MAX_NAME) || !leads(&name) {
            continue;
        }
        let kids: Vec<ObjectId> = d
            .get(b"Kids")
            .ok()
            .and_then(|k| resolve(inc, k))
            .and_then(|k| k.as_array().ok())
            .map(|a| {
                a.iter()
                    .take(MAX_KIDS)
                    .filter_map(|k| k.as_reference().ok())
                    .collect()
            })
            .unwrap_or_default();
        let matches = |name: &Option<String>| match (name, target) {
            (Some(n), Some(t)) => n == t,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if kids.is_empty() {
            if matches(&name) {
                let widgets = if is_widget(d) { vec![id] } else { Vec::new() };
                out.push((name.unwrap_or_default(), Field { id, widgets }));
            }
            continue;
        }
        let mut widgets = Vec::new();
        for kid in kids.iter().rev() {
            match dict(inc, *kid) {
                Some(k) if !k.has(b"T") && is_widget(k) => widgets.push(*kid),
                Some(_) if pushed < MAX_NODES => {
                    pushed += 1;
                    stack.push((*kid, name.clone(), depth + 1));
                }
                _ => {}
            }
        }
        if !widgets.is_empty() && matches(&name) {
            widgets.reverse();
            out.push((name.unwrap_or_default(), Field { id, widgets }));
        }
    }
    out
}

fn find(inc: &IncrementalDocument, target: &str) -> Vec<Field> {
    collect(inc, Some(target))
        .into_iter()
        .map(|(_, f)| f)
        .collect()
}

/// Atributo herdável do campo `id` (ele e os pais).
fn attr<'a>(inc: &'a IncrementalDocument, id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut current = Some(id);
    let mut seen = HashSet::new();
    while let Some(id) = current {
        if seen.len() >= MAX_DEPTH || !seen.insert(id) {
            return None;
        }
        let d = dict(inc, id)?;
        if let Ok(v) = d.get(key) {
            return resolve(inc, v);
        }
        current = d.get(b"Parent").and_then(Object::as_reference).ok();
    }
    None
}

fn flags(inc: &IncrementalDocument, id: ObjectId) -> i64 {
    attr(inc, id, b"Ff")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(0)
}

fn max_len(inc: &IncrementalDocument, id: ObjectId) -> Option<i64> {
    attr(inc, id, b"MaxLen").and_then(|v| v.as_i64().ok())
}

/// Uma opção de lista: posição na `/Opt` bruta, exportação e texto mostrado.
struct Choice {
    index: usize,
    value: String,
    label: String,
}

/// Opções de uma lista.
fn options(inc: &IncrementalDocument, id: ObjectId) -> Vec<Choice> {
    let Some(opt) = attr(inc, id, b"Opt").and_then(|o| o.as_array().ok()) else {
        return Vec::new();
    };
    let text = |o: &Object| -> Option<String> {
        match resolve(inc, o)? {
            Object::String(s, _) => Some(decode_text_string(s)),
            Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
            _ => None,
        }
    };
    opt.iter()
        .take(MAX_OPTIONS)
        .enumerate()
        .filter_map(|(index, o)| {
            let (value, label) = match resolve(inc, o)? {
                Object::Array(pair) => {
                    let value = text(pair.first()?)?;
                    let label = pair.get(1).and_then(text).unwrap_or_else(|| value.clone());
                    (value, label)
                }
                other => text(other).map(|v| (v.clone(), v))?,
            };
            Some(Choice {
                index,
                value,
                label,
            })
        })
        .collect()
}

/// Estados ligados de um widget (nomes de `/AP /N` além de `Off`).
fn states(inc: &IncrementalDocument, widget: ObjectId) -> Vec<Vec<u8>> {
    dict(inc, widget)
        .and_then(|w| w.get(b"AP").ok())
        .and_then(|ap| resolve(inc, ap))
        .and_then(|ap| ap.as_dict().ok())
        .and_then(|ap| ap.get(b"N").ok())
        .and_then(|n| resolve(inc, n))
        .and_then(|n| n.as_dict().ok())
        .map(|n| {
            n.iter()
                .map(|(k, _)| k.clone())
                .filter(|k| k != b"Off")
                .collect()
        })
        .unwrap_or_default()
}

/// Dicionário do objeto na atualização (copiado do original na primeira
/// vez), para alterar.
fn editable(inc: &mut IncrementalDocument, id: ObjectId) -> Result<&mut Dictionary, EditError> {
    inc.opt_clone_object_to_new_document(id)
        .map_err(|_| EditError::Unsupported)?;
    inc.new_document
        .get_dictionary_mut(id)
        .map_err(|_| EditError::Unsupported)
}

/// Grava o valor em todos os campos com o nome `name`. Os atributos que
/// limitam o valor (somente leitura, tamanho, opções) valem de todos eles.
pub(super) fn set(
    inc: &mut IncrementalDocument,
    forms: &mut Forms,
    name: &str,
    value: &FieldValue,
) -> Result<(), EditError> {
    let fields = find(inc, name);
    let Some(first) = fields.first() else {
        return Err(EditError::FieldNotFound);
    };
    let ft = attr(inc, first.id, b"FT")
        .and_then(name_of)
        .map(<[u8]>::to_vec)
        .unwrap_or_default();
    if fields
        .iter()
        .any(|f| attr(inc, f.id, b"FT").and_then(name_of) != Some(ft.as_slice()))
    {
        return Err(EditError::Invalid("field type"));
    }
    if fields
        .iter()
        .any(|f| flags(inc, f.id) & flag::READ_ONLY != 0)
    {
        return Err(EditError::ReadOnly);
    }
    let ff = flags(inc, first.id);
    match (ft.as_slice(), value) {
        (b"Tx", FieldValue::Text { text }) if ff & flag::FILE_SELECT == 0 => {
            set_text(inc, forms, &fields, text)?
        }
        (b"Ch", FieldValue::Choice { values }) => set_choice(inc, forms, &fields, values)?,
        (b"Btn", FieldValue::State { state }) if ff & flag::PUSHBUTTON == 0 => {
            set_state(inc, &fields, ff, state.as_deref())?
        }
        _ => return Err(EditError::Invalid("field value")),
    }
    drop_xfa(inc, forms)
}

fn set_text(
    inc: &mut IncrementalDocument,
    forms: &mut Forms,
    fields: &[Field],
    text: &str,
) -> Result<(), EditError> {
    let n = text.chars().count() as i64;
    if fields
        .iter()
        .any(|f| max_len(inc, f.id).is_some_and(|m| n > m))
    {
        return Err(EditError::Invalid("text longer than the field allows"));
    }
    if text.contains('\n')
        && fields
            .iter()
            .any(|f| flags(inc, f.id) & flag::MULTILINE == 0)
    {
        return Err(EditError::Invalid("line break in a single-line field"));
    }
    super::encodable(text)?;
    for f in fields {
        editable(inc, f.id)?.set("V", annot::text_string(text));
        paint_text(inc, forms, f.id, &f.widgets, text)?;
    }
    Ok(())
}

/// Aparência de texto dos widgets com o valor `text`.
fn paint_text(
    inc: &mut IncrementalDocument,
    forms: &mut Forms,
    field: ObjectId,
    widgets: &[ObjectId],
    text: &str,
) -> Result<(), EditError> {
    let ff = flags(inc, field);
    let comb = (ff & flag::COMB != 0)
        .then(|| max_len(inc, field))
        .flatten()
        .filter(|m| *m > 0)
        .map(|m| m.min(MAX_COMB) as usize);
    for w in widgets {
        let look = if ff & flag::PASSWORD != 0 {
            Look::Text("*".repeat(text.chars().count()))
        } else {
            Look::Text(text.to_string())
        };
        appear(inc, forms, *w, look, ff & flag::MULTILINE != 0, comb)?;
    }
    Ok(())
}

fn set_choice(
    inc: &mut IncrementalDocument,
    forms: &mut Forms,
    fields: &[Field],
    values: &[String],
) -> Result<(), EditError> {
    for f in fields {
        let ff = flags(inc, f.id);
        let combo = ff & flag::COMBO != 0;
        if values.len() > 1 && (combo || ff & flag::MULTI_SELECT == 0) {
            return Err(EditError::Invalid("more than one choice"));
        }
        let free = combo && ff & flag::EDIT != 0;
        let opts = options(inc, f.id);
        for v in values {
            if !opts.iter().any(|o| &o.value == v) {
                if !free {
                    return Err(EditError::Invalid("choice not in the list"));
                }
                super::encodable(v)?;
            }
        }
    }
    for f in fields {
        let ff = flags(inc, f.id);
        let opts = options(inc, f.id);
        let mut picked: Vec<usize> = values
            .iter()
            .filter_map(|v| opts.iter().find(|o| &o.value == v).map(|o| o.index))
            .collect();
        picked.sort_unstable();
        picked.dedup();
        let d = editable(inc, f.id)?;
        match values {
            [] => {
                d.remove(b"V");
            }
            [one] => d.set("V", annot::text_string(one)),
            many => d.set(
                "V",
                many.iter()
                    .map(|v| annot::text_string(v))
                    .collect::<Vec<_>>(),
            ),
        }
        if ff & flag::COMBO != 0 || picked.is_empty() {
            d.remove(b"I");
        } else {
            d.set(
                "I",
                picked
                    .iter()
                    .map(|&i| Object::Integer(i as i64))
                    .collect::<Vec<_>>(),
            );
        }
        paint_choice(inc, forms, f.id, &f.widgets, values)?;
    }
    Ok(())
}

/// Aparência de suspensa (o texto da escolha) ou de lista (as opções, com
/// as escolhidas marcadas) dos widgets.
fn paint_choice(
    inc: &mut IncrementalDocument,
    forms: &mut Forms,
    field: ObjectId,
    widgets: &[ObjectId],
    values: &[String],
) -> Result<(), EditError> {
    let ff = flags(inc, field);
    let opts = options(inc, field);
    let look = if ff & flag::COMBO != 0 {
        let shown = values
            .first()
            .map(|v| {
                opts.iter()
                    .find(|o| &o.value == v)
                    .map_or_else(|| v.clone(), |o| o.label.clone())
            })
            .unwrap_or_default();
        Look::Text(shown)
    } else {
        // Posições na lista mostrada (opções lidas, na ordem).
        let picked: Vec<usize> = opts
            .iter()
            .enumerate()
            .filter(|(_, o)| values.contains(&o.value))
            .map(|(i, _)| i)
            .collect();
        let top = attr(inc, field, b"TI")
            .and_then(|v| v.as_i64().ok())
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(0);
        Look::List {
            labels: opts.iter().map(|o| o.label.clone()).collect(),
            top: top.min(picked.first().copied().unwrap_or(top)),
            picked,
        }
    };
    for w in widgets {
        let look = match &look {
            Look::Text(t) => Look::Text(t.clone()),
            Look::List {
                labels,
                picked,
                top,
            } => Look::List {
                labels: labels.clone(),
                picked: picked.clone(),
                top: *top,
            },
        };
        appear(inc, forms, *w, look, false, None)?;
    }
    Ok(())
}

fn set_state(
    inc: &mut IncrementalDocument,
    fields: &[Field],
    ff: i64,
    state: Option<&str>,
) -> Result<(), EditError> {
    let widgets: Vec<(ObjectId, Vec<Vec<u8>>)> = fields
        .iter()
        .flat_map(|f| f.widgets.iter())
        .map(|w| (*w, states(inc, *w)))
        .collect();
    match state {
        Some(s) => {
            if s == "Off"
                || !widgets
                    .iter()
                    .any(|(_, st)| st.iter().any(|x| x == s.as_bytes()))
            {
                return Err(EditError::Invalid("field state"));
            }
        }
        None if ff & flag::RADIO != 0 && ff & flag::NO_TOGGLE_TO_OFF != 0 => {
            return Err(EditError::Invalid("field state"));
        }
        None => {}
    }
    let on = state.unwrap_or("Off");
    for f in fields {
        editable(inc, f.id)?.set("V", Object::Name(on.as_bytes().to_vec()));
    }
    for (w, st) in widgets {
        let as_ = if st.iter().any(|x| x == on.as_bytes()) {
            on
        } else {
            "Off"
        };
        editable(inc, w)?.set("AS", Object::Name(as_.as_bytes().to_vec()));
    }
    Ok(())
}

/// Antes de achatar: texto e listas sem aparência normal (ou todos, com
/// `/NeedAppearances`) ganham a aparência do valor atual, para a cópia
/// mostrar o que a interface mostra.
pub(super) fn refresh(inc: &mut IncrementalDocument, forms: &mut Forms) -> Result<(), EditError> {
    let all = acroform(inc)
        .and_then(|f| f.get(b"NeedAppearances").ok())
        .and_then(|v| v.as_bool().ok())
        .unwrap_or(false);
    for (_, f) in collect(inc, None) {
        let ft = attr(inc, f.id, b"FT").and_then(name_of).map(<[u8]>::to_vec);
        let ff = flags(inc, f.id);
        let values: Vec<String> = match attr(inc, f.id, b"V") {
            Some(Object::Array(a)) => a
                .iter()
                .take(MAX_OPTIONS)
                .filter_map(|v| resolve(inc, v)?.as_str().ok().map(decode_text_string))
                .collect(),
            Some(Object::String(s, _)) => vec![decode_text_string(s)],
            _ => Vec::new(),
        };
        // Com `/NeedAppearances`, uma aparência existente só é refeita se o
        // valor couber na Helvetica: senão a do arquivo (talvez com fonte
        // própria) fica melhor que a nossa com `?`.
        // Numa lista, o desenho mostra os rótulos da `/Opt`; numa suspensa,
        // o rótulo da escolha.
        let opts = if ft.as_deref() == Some(b"Ch") {
            options(inc, f.id)
        } else {
            Vec::new()
        };
        let shown: Vec<&str> = if ff & flag::COMBO == 0 && !opts.is_empty() {
            opts.iter().map(|o| o.label.as_str()).collect()
        } else {
            values
                .iter()
                .map(|v| {
                    opts.iter()
                        .find(|o| &o.value == v)
                        .map_or(v.as_str(), |o| o.label.as_str())
                })
                .collect()
        };
        let fits = shown
            .iter()
            .all(|v| v.split(['\n', '\r']).all(|l| font::encode(l).is_ok()));
        let widgets: Vec<ObjectId> = f
            .widgets
            .iter()
            .copied()
            .filter(|w| !has_normal(inc, *w) || (all && fits))
            .collect();
        if widgets.is_empty() {
            continue;
        }
        match ft.as_deref() {
            Some(b"Tx") if ff & flag::FILE_SELECT == 0 => {
                let text: String = values
                    .first()
                    .map(|t| t.chars().take(super::MAX_TEXT).collect())
                    .unwrap_or_default();
                let text = text.replace("\r\n", "\n").replace('\r', "\n");
                paint_text(inc, forms, f.id, &widgets, &text)?;
            }
            Some(b"Ch") => paint_choice(inc, forms, f.id, &widgets, &values)?,
            _ => {}
        }
    }
    Ok(())
}

/// O widget tem aparência normal (`/AP /N`).
fn has_normal(inc: &IncrementalDocument, widget: ObjectId) -> bool {
    dict(inc, widget)
        .and_then(|w| w.get(b"AP").ok())
        .and_then(|ap| resolve(inc, ap))
        .and_then(|ap| ap.as_dict().ok())
        .is_some_and(|ap| ap.has(b"N"))
}

/// Preencher tira o `/XFA`: um formulário híbrido mostraria o valor antigo
/// nos leitores que preferem o XFA.
fn drop_xfa(inc: &mut IncrementalDocument, forms: &mut Forms) -> Result<(), EditError> {
    if forms.xfa_dropped {
        return Ok(());
    }
    forms.xfa_dropped = true;
    let Some(form) = acroform(inc) else {
        return Ok(());
    };
    if !form.has(b"XFA") {
        return Ok(());
    }
    let root = inc
        .get_prev_documents()
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(|_| EditError::Unsupported)?;
    let form_ref = dict(inc, root)
        .and_then(|c| c.get(b"AcroForm").ok())
        .and_then(|f| f.as_reference().ok());
    match form_ref {
        Some(id) => {
            editable(inc, id)?.remove(b"XFA");
        }
        None => {
            if let Ok(Object::Dictionary(f)) = editable(inc, root)?.get_mut(b"AcroForm") {
                f.remove(b"XFA");
            }
        }
    }
    Ok(())
}

/// O que a aparência mostra.
enum Look {
    Text(String),
    List {
        labels: Vec<String>,
        picked: Vec<usize>,
        top: usize,
    },
}

/// Cor de `/MK /BG` ou `/MK /BC` (cinza, RGB ou CMYK); vazia é nenhuma.
fn mk_color(inc: &IncrementalDocument, mk: Option<&Dictionary>, key: &[u8]) -> Option<Rgb> {
    let a = resolve(inc, mk?.get(key).ok()?)?.as_array().ok()?;
    let v: Vec<f32> = a
        .iter()
        .filter_map(|x| x.as_float().ok())
        .map(|x| {
            if x.is_finite() {
                x.clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect();
    match v.as_slice() {
        [g] => Some(Rgb {
            r: *g,
            g: *g,
            b: *g,
        }),
        [r, g, b] => Some(Rgb {
            r: *r,
            g: *g,
            b: *b,
        }),
        [c, m, y, k] => Some(Rgb {
            r: (1.0 - c) * (1.0 - k),
            g: (1.0 - m) * (1.0 - k),
            b: (1.0 - y) * (1.0 - k),
        }),
        _ => None,
    }
}

/// Texto em WinAnsi para a aparência: o que não cabe vira `?` (o texto
/// digitado já foi conferido; isto vale para opções do arquivo).
fn lossy(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| font::encode_char(if c == '\t' { ' ' } else { c }).unwrap_or(b'?'))
        .collect()
}

/// Aparência nova do widget.
fn appear(
    inc: &mut IncrementalDocument,
    forms: &mut Forms,
    widget: ObjectId,
    look: Look,
    multiline: bool,
    comb: Option<usize>,
) -> Result<(), EditError> {
    let Some(w) = dict(inc, widget) else {
        return Ok(());
    };
    let Some(rect) = w
        .get(b"Rect")
        .ok()
        .and_then(|r| resolve(inc, r))
        .and_then(|r| r.as_array().ok())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_float().ok())
                .collect::<Vec<f32>>()
        })
        .filter(|v| v.len() == 4 && v.iter().all(|x| x.is_finite()))
    else {
        return Ok(());
    };
    let (rw, rh) = ((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs());
    if !(rw.is_finite() && rh.is_finite()) || rw < 1.0 || rh < 1.0 || rw > 20_000.0 || rh > 20_000.0
    {
        return Ok(());
    }
    let mk = w
        .get(b"MK")
        .ok()
        .and_then(|m| resolve(inc, m))
        .and_then(|m| m.as_dict().ok());
    let rotation = mk
        .and_then(|m| m.get(b"R").ok())
        .and_then(|r| r.as_i64().ok())
        .unwrap_or(0)
        .rem_euclid(360);
    let rotation = rotation - rotation % 90;
    let bg = mk_color(inc, mk, b"BG");
    let bc = mk_color(inc, mk, b"BC");
    let border = w
        .get(b"BS")
        .ok()
        .and_then(|b| resolve(inc, b))
        .and_then(|b| b.as_dict().ok())
        .and_then(|b| b.get(b"W").ok())
        .and_then(|v| v.as_float().ok())
        .filter(|v| v.is_finite())
        .map_or(if bc.is_some() { 1.0 } else { 0.0 }, |v| v.clamp(0.0, 20.0));
    let da = attr(inc, widget, b"DA")
        .or_else(|| acroform(inc).and_then(|f| f.get(b"DA").ok()))
        .and_then(|d| d.as_str().ok())
        .map(<[u8]>::to_vec)
        .unwrap_or_default();
    let (size, color) = parse_da(&da);
    let color = color.unwrap_or(Rgb {
        r: 0.0,
        g: 0.0,
        b: 0.0,
    });
    let align = attr(inc, widget, b"Q")
        .or_else(|| acroform(inc).and_then(|f| f.get(b"Q").ok()))
        .and_then(|q| q.as_i64().ok())
        .unwrap_or(0)
        .clamp(0, 2);
    let (bw, bh) = if rotation % 180 == 0 {
        (rw, rh)
    } else {
        (rh, rw)
    };
    let matrix = match rotation {
        90 => Some([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]),
        180 => Some([-1.0, 0.0, 0.0, -1.0, 0.0, 0.0]),
        270 => Some([0.0, -1.0, 1.0, 0.0, 0.0, 0.0]),
        _ => None,
    };
    let content = layout(
        &look, bw, bh, border, bg, bc, size, color, align, multiline, comb,
    );
    let helv = match forms.helv {
        Some(id) => id,
        None => {
            let id = add(inc, annot::helvetica())?;
            forms.helv = Some(id);
            id
        }
    };
    let resources = dictionary! { "Font" => dictionary! { FONT => helv } };
    let stream = form(
        [0.0, 0.0, f64::from(bw), f64::from(bh)],
        matrix,
        resources,
        content,
    );
    let ap = add(inc, stream)?;
    editable(inc, widget)?.set("AP", dictionary! { "N" => ap });
    Ok(())
}

/// Conteúdo da aparência na caixa `bw × bh` (já de pé).
#[allow(clippy::too_many_arguments)]
fn layout(
    look: &Look,
    bw: f32,
    bh: f32,
    border: f32,
    bg: Option<Rgb>,
    bc: Option<Rgb>,
    size: f32,
    color: Rgb,
    align: i64,
    multiline: bool,
    comb: Option<usize>,
) -> String {
    let n = |v: f32| num(f64::from(v));
    let mut c = String::new();
    if let Some(bg) = bg {
        let _ = writeln!(c, "{} 0 0 {} {} re f", rgb_fill(bg), n(bw), n(bh));
    }
    if let (Some(bc), true) = (bc, border > 0.0) {
        let _ = writeln!(
            c,
            "{} {} w {} {} {} {} re S",
            rgb_stroke(bc),
            n(border),
            n(border / 2.0),
            n(border / 2.0),
            n(bw - border),
            n(bh - border)
        );
    }
    let pad = (border * 2.0).max(1.0);
    let (iw, ih) = ((bw - 2.0 * pad).max(0.0), (bh - 2.0 * pad).max(0.0));
    let _ = writeln!(
        c,
        "/Tx BMC q {} {} {} {} re W n",
        n(pad),
        n(pad),
        n(iw),
        n(ih)
    );
    let start = |c: &mut String, s: f32| {
        let _ = writeln!(c, "BT /{FONT} {} Tf {}", n(s), rgb_fill(color));
    };
    let x_for = |w: f32| match align {
        1 => (bw - w) / 2.0,
        2 => bw - pad - 1.0 - w,
        _ => pad + 1.0,
    };
    match look {
        Look::Text(text) if multiline => {
            let bytes: Vec<Vec<u8>> = text.split('\n').map(lossy).collect();
            let wrap = |s: f32| -> Vec<Vec<u8>> {
                bytes
                    .iter()
                    .flat_map(|p| font::wrap(p, s, (iw - 2.0).max(1.0)))
                    .collect()
            };
            let s = if size > 0.0 {
                size
            } else {
                let mut s = AUTO_SIZE;
                while s > MIN_SIZE && wrap(s).len() as f32 * s * LEADING > ih {
                    s -= 0.5;
                }
                s
            };
            start(&mut c, s);
            let mut y = bh - pad - s * ASCENT - 1.0;
            for line in wrap(s) {
                if y < -s {
                    break;
                }
                let x = x_for(font::width(&line, s));
                let _ = writeln!(
                    c,
                    "1 0 0 1 {} {} Tm {} Tj",
                    n(x),
                    n(y),
                    font::literal(&line)
                );
                y -= s * LEADING;
            }
            c.push_str("ET\n");
        }
        Look::Text(text) => {
            let line = lossy(&text.replace('\n', " "));
            let s = if size > 0.0 {
                size
            } else {
                let fit_h = (ih / 1.15).clamp(MIN_SIZE, AUTO_SIZE);
                let w = font::width(&line, 1.0);
                let target = if let Some(cells) = comb {
                    bw / cells as f32
                } else {
                    iw - 2.0
                };
                let fit_w = if comb.is_none() && w > 0.0 {
                    target / w
                } else {
                    fit_h
                };
                fit_h.min(fit_w).max(MIN_SIZE)
            };
            start(&mut c, s);
            let y = (bh - s * ASCENT) / 2.0;
            match comb {
                Some(cells) => {
                    let cell = bw / cells as f32;
                    for (i, b) in line.iter().take(cells).enumerate() {
                        let cw = font::width(&[*b], s);
                        let x = i as f32 * cell + (cell - cw) / 2.0;
                        let _ = writeln!(
                            c,
                            "1 0 0 1 {} {} Tm {} Tj",
                            n(x),
                            n(y),
                            font::literal(&[*b])
                        );
                    }
                }
                None => {
                    let x = x_for(font::width(&line, s));
                    let _ = writeln!(
                        c,
                        "1 0 0 1 {} {} Tm {} Tj",
                        n(x),
                        n(y),
                        font::literal(&line)
                    );
                }
            }
            c.push_str("ET\n");
        }
        Look::List {
            labels,
            picked,
            top,
        } => {
            let s = if size > 0.0 { size } else { AUTO_SIZE };
            let row = s * LEADING;
            let mut y = bh - pad;
            for (i, label) in labels.iter().enumerate().skip(*top) {
                if y < pad {
                    break;
                }
                if picked.contains(&i) {
                    let _ = writeln!(
                        c,
                        "{} {} {} {} {} re f",
                        rgb_fill(SELECTED),
                        n(pad),
                        n(y - row),
                        n(iw),
                        n(row)
                    );
                }
                let line = lossy(label);
                start(&mut c, s);
                let base = y - row + (row - s * ASCENT) / 2.0;
                let _ = writeln!(
                    c,
                    "1 0 0 1 {} {} Tm {} Tj ET",
                    n(pad + 1.0),
                    n(base),
                    font::literal(&line)
                );
                y -= row;
            }
        }
    }
    c.push_str("Q EMC\n");
    c
}

/// Números de um array (`/Rect`, `/BBox`, `/Matrix`) com `n` entradas
/// finitas.
fn floats(inc: &IncrementalDocument, o: Option<&Object>, n: usize) -> Option<Vec<f64>> {
    let a = resolve(inc, o?)?.as_array().ok()?;
    let v: Vec<f64> = a
        .iter()
        .filter_map(|x| resolve(inc, x)?.as_float().ok())
        .map(f64::from)
        .collect();
    (v.len() == n && v.iter().all(|x| x.is_finite())).then_some(v)
}

/// Aparência visível do widget e a matriz que a leva ao `/Rect` (PDF
/// 32000-1, 12.5.5); `None` se escondido ou sem aparência.
pub(super) fn placement(inc: &IncrementalDocument, entry: &Object) -> Option<(ObjectId, [f64; 6])> {
    let w = resolve(inc, entry)?.as_dict().ok()?;
    let f = w.get(b"F").ok().and_then(|f| f.as_i64().ok()).unwrap_or(0);
    if f & (2 | 32) != 0 {
        return None;
    }
    let ap = resolve(inc, w.get(b"AP").ok()?)?.as_dict().ok()?;
    let n = ap.get(b"N").ok()?;
    let id = match n {
        Object::Reference(id) => match object(inc, *id)? {
            Object::Stream(_) => *id,
            Object::Dictionary(states) => {
                let state = w.get(b"AS").ok()?.as_name().ok()?;
                states.get(state).ok()?.as_reference().ok()?
            }
            _ => return None,
        },
        Object::Dictionary(states) => {
            let state = w.get(b"AS").ok()?.as_name().ok()?;
            states.get(state).ok()?.as_reference().ok()?
        }
        _ => return None,
    };
    let stream = object(inc, id)?.as_stream().ok()?;
    let bbox = floats(inc, stream.dict.get(b"BBox").ok(), 4)?;
    let m = floats(inc, stream.dict.get(b"Matrix").ok(), 6)
        .unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let r = floats(inc, w.get(b"Rect").ok(), 4)?;
    let (rx0, ry0, rx1, ry1) = (
        r[0].min(r[2]),
        r[1].min(r[3]),
        r[0].max(r[2]),
        r[1].max(r[3]),
    );
    let corners = [
        (bbox[0], bbox[1]),
        (bbox[2], bbox[1]),
        (bbox[0], bbox[3]),
        (bbox[2], bbox[3]),
    ]
    .map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]));
    let b = super::geom::bbox(&corners, 0.0);
    let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
    if bw.abs() < 1e-6 || bh.abs() < 1e-6 || rx1 - rx0 < 1e-6 || ry1 - ry0 < 1e-6 {
        return None;
    }
    let (sx, sy) = ((rx1 - rx0) / bw, (ry1 - ry0) / bh);
    let cm = [sx, 0.0, 0.0, sy, rx0 - sx * b[0], ry0 - sy * b[1]];
    cm.iter().all(|v| v.is_finite()).then_some((id, cm))
}

/// A aparência vira XObject de formulário (`/Subtype /Form`), se o arquivo
/// não o disse.
pub(super) fn as_form(
    inc: &mut IncrementalDocument,
    forms: &mut Forms,
    id: ObjectId,
) -> Result<(), EditError> {
    let Some(stream) = object(inc, id).and_then(|o| o.as_stream().ok()) else {
        return Ok(());
    };
    let is_form = stream.dict.get(b"Subtype").ok().and_then(name_of) == Some(b"Form".as_slice());
    let has_res = stream.dict.has(b"Resources");
    // Aparência sem recursos próprios usa os do formulário (`/DR`), que
    // saem com o `/AcroForm`: passam a ser dela, por referência (um objeto
    // só para todas).
    let dr = if has_res {
        None
    } else {
        match forms.dr {
            Some(dr) => dr,
            None => {
                let dr = match acroform(inc).and_then(|f| f.get(b"DR").ok()) {
                    Some(Object::Reference(r)) if dict(inc, *r).is_some() => Some(*r),
                    Some(Object::Dictionary(d)) => Some(add(inc, d.clone())?),
                    _ => None,
                };
                forms.dr = Some(dr);
                dr
            }
        }
    };
    if is_form && dr.is_none() {
        return Ok(());
    }
    inc.opt_clone_object_to_new_document(id)
        .map_err(|_| EditError::Unsupported)?;
    let stream = inc
        .new_document
        .get_object_mut(id)
        .and_then(Object::as_stream_mut)
        .map_err(|_| EditError::Unsupported)?;
    stream.dict.set("Type", "XObject");
    stream.dict.set("Subtype", "Form");
    if let Some(dr) = dr {
        stream.dict.set("Resources", dr);
    }
    Ok(())
}

/// Tira o `/AcroForm` do catálogo (formulário achatado).
pub(super) fn drop_acroform(inc: &mut IncrementalDocument) -> Result<(), EditError> {
    let root = inc
        .get_prev_documents()
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(|_| EditError::Unsupported)?;
    if dict(inc, root).is_some_and(|c| c.has(b"AcroForm")) {
        editable(inc, root)?.remove(b"AcroForm");
    }
    Ok(())
}
