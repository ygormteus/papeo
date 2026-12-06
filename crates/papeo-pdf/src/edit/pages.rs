//! Páginas (spec 37 R24–R27): girar, excluir, mover, duplicar, inserir em
//! branco e de outro PDF, extrair e juntar.
//!
//! A lista de operações continua a fonte da verdade: o planejador percorre a
//! lista na ordem e acompanha a arrumação das páginas. Cada página final é
//! uma "base" (as do original, depois as acrescentadas: em branco, de outro
//! PDF, cópias) com quartos de volta. As operações de conteúdo, que dizem a
//! página pela posição de quando se aplicam, passam a dizer a base e o giro
//! daquela hora. A montagem tem três fases:
//!
//! 0. se há páginas acrescentadas, um documento combinado (reescrita
//!    completa pelo `lopdf`) com as bases na ordem;
//! 1. a montagem incremental de sempre, com a conversão de coordenadas de
//!    cada operação girada como a página estava;
//! 2. a reescrita completa com a ordem final, o `/Rotate` e a limpeza do que
//!    apontava para páginas excluídas (R27).

use super::{EditError, Op, MAX_OPS};
use crate::document::Document;
use lopdf::{dictionary, Dictionary, Object, ObjectId};
use std::collections::{HashMap, HashSet};

/// Teto de páginas no documento montado.
pub const MAX_PAGES: usize = 10_000;
/// Lado máximo de uma página em branco, em pontos (limite do PDF).
pub const MAX_SIDE: f32 = 14_400.0;
/// Teto de itens lidos no sumário, nos destinos nomeados e nos campos.
const MAX_NODES: usize = 200_000;
/// Profundidade máxima das árvores percorridas.
const MAX_DEPTH: usize = 64;

/// Página acrescentada ao original.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Extra {
    Blank {
        w: f32,
        h: f32,
    },
    /// Página `page` da importação `import` (uma por `InsertPages`).
    Import {
        import: usize,
        page: usize,
    },
    /// Cópia da base `of`, como ela é no documento combinado.
    Copy {
        of: usize,
    },
}

/// O que a lista faz com as páginas.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// Bases acrescentadas (a base `n + k` é `extras[k]`).
    pub(crate) extras: Vec<Extra>,
    /// Documento de origem de cada importação (índice em `sources`).
    pub(crate) imports: Vec<usize>,
    /// Ordem final: (base, quartos de volta no sentido horário).
    pub(crate) order: Vec<(usize, u8)>,
    /// Operações de conteúdo e de campo com a base no lugar da posição, e o
    /// giro da página quando se aplicam.
    pub(crate) ops: Vec<(Op, u8)>,
    /// Tamanho na tela de cada base, sem o giro da lista.
    pub(crate) sizes: Vec<(f32, f32)>,
}

impl Op {
    /// Operação sobre a arrumação das páginas.
    pub(crate) fn is_page_op(&self) -> bool {
        matches!(
            self,
            Op::RotatePages { .. }
                | Op::DeletePages { .. }
                | Op::MovePages { .. }
                | Op::DuplicatePages { .. }
                | Op::InsertBlank { .. }
                | Op::InsertPages { .. }
        )
    }

    fn set_page(&mut self, base: usize) {
        match self {
            Op::AddAnnotation { page, .. }
            | Op::ReplaceAnnotation { page, .. }
            | Op::DeleteAnnotation { page, .. }
            | Op::AddText { page, .. }
            | Op::Cover { page, .. }
            | Op::Stamp { page, .. }
            | Op::ReplaceText { page, .. } => *page = base,
            _ => {}
        }
    }
}

/// Tamanho na tela depois de `q` quartos de volta.
pub(crate) fn turned(size: (f32, f32), q: u8) -> (f32, f32) {
    if q % 2 == 1 {
        (size.1, size.0)
    } else {
        size
    }
}

/// Posições escolhidas: não vazias, dentro da lista, sem repetição, em
/// ordem.
fn selection(pages: &[usize], len: usize) -> Result<Vec<usize>, EditError> {
    if pages.is_empty() || pages.len() > MAX_PAGES {
        return Err(EditError::Invalid("page selection"));
    }
    let mut sel = pages.to_vec();
    sel.sort_unstable();
    sel.dedup();
    if let Some(&p) = sel.iter().find(|&&p| p >= len) {
        return Err(EditError::PageOutOfRange(p));
    }
    Ok(sel)
}

/// Percorre a lista e devolve o plano. `sizes` são os tamanhos na tela das
/// páginas do documento; `sources`, os documentos que `InsertPages` cita.
pub(crate) fn plan(
    ops: &[Op],
    sizes: &[(f32, f32)],
    sources: &[Document],
) -> Result<Plan, EditError> {
    if ops.len() > MAX_OPS {
        return Err(EditError::Invalid("too many operations"));
    }
    let n = sizes.len();
    let mut p = Plan {
        sizes: sizes.to_vec(),
        ..Plan::default()
    };
    let mut cur: Vec<(usize, u8)> = (0..n).map(|b| (b, 0)).collect();
    // Operações de conteúdo de cada base, para as cópias.
    let mut by_base: HashMap<usize, Vec<usize>> = HashMap::new();
    // Bytes de texto e imagem copiados para as cópias de página.
    let mut replayed = 0usize;
    for op in ops {
        match op {
            Op::RotatePages { pages, quarters } => {
                if !(1..=3).contains(quarters) {
                    return Err(EditError::Invalid("rotation"));
                }
                for i in selection(pages, cur.len())? {
                    cur[i].1 = (cur[i].1 + quarters) % 4;
                }
            }
            Op::DeletePages { pages } => {
                let sel = selection(pages, cur.len())?;
                if sel.len() >= cur.len() {
                    return Err(EditError::Invalid("no pages left"));
                }
                // Uma passada só (tirar uma a uma seria quadrático).
                let gone = mask(&sel, cur.len());
                let mut k = 0;
                cur.retain(|_| {
                    k += 1;
                    !gone[k - 1]
                });
            }
            Op::MovePages { pages, to } => {
                let sel = selection(pages, cur.len())?;
                let moved: Vec<(usize, u8)> = sel.iter().map(|&i| cur[i]).collect();
                let gone = mask(&sel, cur.len());
                let mut k = 0;
                cur.retain(|_| {
                    k += 1;
                    !gone[k - 1]
                });
                if *to > cur.len() {
                    return Err(EditError::PageOutOfRange(*to));
                }
                cur.splice(*to..*to, moved);
            }
            Op::DuplicatePages { pages } => {
                let sel = selection(pages, cur.len())?;
                if cur.len() + sel.len() > MAX_PAGES {
                    return Err(EditError::Invalid("too many pages"));
                }
                // As cópias são numeradas de trás para a frente; a lista é
                // refeita numa passada.
                let mut copies: HashMap<usize, (usize, u8)> = HashMap::new();
                for &i in sel.iter().rev() {
                    let (b, q) = cur[i];
                    let c = n + p.extras.len();
                    p.extras.push(Extra::Copy { of: b });
                    p.sizes.push(p.sizes[b]);
                    // A cópia nasce da base como ela é no combinado e recebe
                    // as operações que a base já teve.
                    let earlier = by_base.get(&b).cloned().unwrap_or_default();
                    for e in earlier {
                        let (mut o, oq) = p.ops[e].clone();
                        replayed += weight(&o);
                        if p.ops.len() >= MAX_OPS || replayed > MAX_REPLAYED {
                            return Err(EditError::Invalid("too many operations"));
                        }
                        o.set_page(c);
                        by_base.entry(c).or_default().push(p.ops.len());
                        p.ops.push((o, oq));
                    }
                    copies.insert(i, (c, q));
                }
                let mut next = Vec::with_capacity(cur.len() + copies.len());
                for (i, slot) in cur.iter().enumerate() {
                    next.push(*slot);
                    if let Some(copy) = copies.get(&i) {
                        next.push(*copy);
                    }
                }
                cur = next;
            }
            Op::InsertBlank { at, width, height } => {
                let ok = |v: f32| v.is_finite() && (1.0..=MAX_SIDE).contains(&v);
                if !ok(*width) || !ok(*height) {
                    return Err(EditError::Invalid("page size"));
                }
                if *at > cur.len() {
                    return Err(EditError::PageOutOfRange(*at));
                }
                let c = n + p.extras.len();
                p.extras.push(Extra::Blank {
                    w: *width,
                    h: *height,
                });
                p.sizes.push((*width, *height));
                cur.insert(*at, (c, 0));
            }
            Op::InsertPages { at, source } => {
                let src = sources.get(*source).ok_or(EditError::Invalid("source"))?;
                if *at > cur.len() {
                    return Err(EditError::PageOutOfRange(*at));
                }
                let import = p.imports.len();
                p.imports.push(*source);
                let geometry = src.page_geometry();
                if cur.len() + geometry.len() > MAX_PAGES {
                    return Err(EditError::Invalid("too many pages"));
                }
                let mut added = Vec::with_capacity(geometry.len());
                for (page, g) in geometry.iter().enumerate() {
                    let c = n + p.extras.len();
                    p.extras.push(Extra::Import { import, page });
                    p.sizes.push(g.size);
                    added.push((c, 0));
                }
                cur.splice(*at..*at, added);
            }
            Op::SetField { .. } => p.ops.push((op.clone(), 0)),
            _ => {
                let page = op.page().unwrap_or(usize::MAX);
                let &(b, q) = cur.get(page).ok_or(EditError::PageOutOfRange(page))?;
                let mut o = op.clone();
                o.set_page(b);
                by_base.entry(b).or_default().push(p.ops.len());
                p.ops.push((o, q));
            }
        }
        if cur.len() > MAX_PAGES || p.extras.len() > MAX_PAGES {
            return Err(EditError::Invalid("too many pages"));
        }
    }
    p.order = cur;
    Ok(p)
}

/// Teto dos bytes (texto e imagem) que as cópias de página repetem.
const MAX_REPLAYED: usize = 64 << 20;

/// Bytes que uma operação carrega (o que a cópia duplica na memória).
fn weight(op: &Op) -> usize {
    match op {
        Op::AddText { text, .. } | Op::ReplaceText { text, .. } => text.len(),
        Op::Stamp { mark, .. } => match mark {
            super::Mark::Image { png } => png.len(),
            super::Mark::Typed { text } => text.len(),
            super::Mark::Ink { strokes, .. } => strokes.iter().map(Vec::len).sum::<usize>() * 8,
        },
        _ => 64,
    }
}

/// `true` nas posições de `sel` (já conferidas contra `len`).
fn mask(sel: &[usize], len: usize) -> Vec<bool> {
    let mut m = vec![false; len];
    for &i in sel {
        m[i] = true;
    }
    m
}

/// Páginas do `lopdf` na ordem do `hayro`, cada uma uma vez só.
pub(crate) fn lopdf_pages(doc: &Document, d: &lopdf::Document) -> Result<Vec<ObjectId>, EditError> {
    let geometry = doc.page_geometry();
    let pages: Vec<ObjectId> = d.get_pages().into_values().collect();
    if pages.len() != geometry.len() {
        return Err(EditError::Unsupported);
    }
    let mut seen = HashSet::with_capacity(pages.len());
    for (id, g) in pages.iter().zip(&geometry) {
        if g.id != Some((id.0, i32::from(id.1))) || !seen.insert(*id) {
            return Err(EditError::Unsupported);
        }
    }
    Ok(pages)
}

fn load(doc: &Document) -> Result<lopdf::Document, EditError> {
    // Cifrado: decifrado com a senha; `save` re-cifra (spec 46 R11).
    let mut d = super::load_lopdf(doc)?;
    // Números novos acima de todos os objetos lidos (o `/Size` do arquivo
    // pode mentir).
    let top = d.objects.keys().map(|id| id.0).max().unwrap_or(0);
    d.max_id = d.max_id.max(top);
    Ok(d)
}

/// Atributos herdados da árvore de páginas (`/Resources`, `/MediaBox`,
/// `/CropBox`, `/Rotate`) passam para a própria página, que vai mudar de
/// pai.
fn materialize(d: &mut lopdf::Document, page: ObjectId) -> Result<(), EditError> {
    const KEYS: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
    let mut found: Vec<(&[u8], Object)> = Vec::new();
    {
        let dict = d.get_dictionary(page).map_err(|_| EditError::Unsupported)?;
        let mut parent = dict.get(b"Parent").and_then(Object::as_reference).ok();
        let mut missing: Vec<&[u8]> = KEYS.iter().copied().filter(|k| !dict.has(k)).collect();
        let mut guard = 0;
        while let (Some(id), false) = (parent, missing.is_empty()) {
            guard += 1;
            if guard > MAX_DEPTH {
                break;
            }
            let Ok(node) = d.get_dictionary(id) else {
                break;
            };
            missing.retain(|k| match node.get(k) {
                Ok(v) => {
                    found.push((*k, v.clone()));
                    false
                }
                Err(_) => true,
            });
            parent = node.get(b"Parent").and_then(Object::as_reference).ok();
        }
    }
    let dict = d
        .get_dictionary_mut(page)
        .map_err(|_| EditError::Unsupported)?;
    for (k, v) in found {
        dict.set(k, v);
    }
    if !dict.has(b"Resources") {
        dict.set("Resources", Dictionary::new());
    }
    Ok(())
}

/// Árvore de páginas plana com `pages` na ordem.
fn set_tree(d: &mut lopdf::Document, pages: &[ObjectId]) -> Result<(), EditError> {
    let root = d.new_object_id();
    for &id in pages {
        d.get_dictionary_mut(id)
            .map_err(|_| EditError::Unsupported)?
            .set("Parent", root);
    }
    d.objects.insert(
        root,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => pages.iter().map(|&id| Object::Reference(id)).collect::<Vec<_>>(),
            "Count" => pages.len() as i64,
        }),
    );
    d.catalog_mut()
        .map_err(|_| EditError::Unsupported)?
        .set("Pages", root);
    Ok(())
}

/// Tira o histórico incremental (defeito #575 do `lopdf`), o que ficou
/// solto e grava do zero, com a mesma cifra do arquivo lido (mesmas senhas
/// e permissões, spec 46 R11).
fn save(d: lopdf::Document) -> Result<Vec<u8>, EditError> {
    let state = d.encryption_state.clone();
    save_with(d, state.as_ref())
}

/// [`save`] com a cifra `state` (`None`: sem proteção).
pub(crate) fn save_with(
    mut d: lopdf::Document,
    state: Option<&lopdf::EncryptionState>,
) -> Result<Vec<u8>, EditError> {
    d.trailer.remove(b"Prev");
    d.trailer.remove(b"XRefStm");
    d.prune_objects();
    // `/Size` é o maior número de objeto + 1: depois de tirar os que
    // sobraram, o `max_id` antigo deixaria o `/Size` maior (o `qpdf`
    // avisa).
    d.max_id = d.objects.keys().map(|id| id.0).max().unwrap_or(0);
    d.encryption_state = None;
    if let Some(state) = state {
        d.encrypt(state)
            .map_err(|e| EditError::Verify(e.to_string()))?;
    }
    let mut out = Vec::new();
    d.save_to(&mut out)
        .map_err(|e| EditError::Verify(e.to_string()))?;
    Ok(out)
}

/// Fase 0: o documento com as bases acrescentadas no fim, na ordem.
pub(crate) fn combine(
    doc: &Document,
    sources: &[Document],
    plan: &Plan,
) -> Result<Vec<u8>, EditError> {
    let mut d = load(doc)?;
    let mut bases = lopdf_pages(doc, &d)?;
    for &id in &bases {
        materialize(&mut d, id)?;
    }
    let mut imported: Vec<Vec<ObjectId>> = Vec::with_capacity(plan.imports.len());
    for &s in &plan.imports {
        let source = sources.get(s).ok_or(EditError::Invalid("source"))?;
        let mut src = load(source)?;
        for id in lopdf_pages(source, &src)? {
            materialize(&mut src, id)?;
        }
        src.renumber_objects_with(d.max_id + 1);
        let pages: Vec<ObjectId> = src.get_pages().into_values().collect();
        for &page in &pages {
            drop_structure_refs(&mut src, page);
        }
        let fields = src
            .catalog()
            .ok()
            .and_then(|c| c.get(b"AcroForm").ok())
            .and_then(|a| src.dereference(a).ok())
            .and_then(|(_, a)| a.as_dict().ok())
            .cloned();
        d.max_id = d
            .max_id
            .max(src.objects.keys().map(|id| id.0).max().unwrap_or(0));
        d.objects.extend(std::mem::take(&mut src.objects));
        if let Some(form) = fields {
            merge_form(&mut d, &form)?;
        }
        imported.push(pages);
    }
    for extra in &plan.extras {
        let id = match *extra {
            Extra::Blank { w, h } => d.add_object(dictionary! {
                "Type" => "Page",
                "MediaBox" => vec![0.into(), 0.into(), Object::Real(w), Object::Real(h)],
                "Resources" => Dictionary::new(),
            }),
            Extra::Import { import, page } => *imported
                .get(import)
                .and_then(|p| p.get(page))
                .ok_or(EditError::Unsupported)?,
            Extra::Copy { of } => {
                let from = *bases.get(of).ok_or(EditError::Unsupported)?;
                copy_page(&mut d, from)?
            }
        };
        bases.push(id);
    }
    set_tree(&mut d, &bases)?;
    save(d)
}

/// Página importada: `/StructParents` (e `/StructParent` das anotações)
/// apontariam para o `/ParentTree` do outro documento; `/Tabs /S` também
/// depende da estrutura.
fn drop_structure_refs(d: &mut lopdf::Document, page: ObjectId) {
    let Ok(dict) = d.get_dictionary(page) else {
        return;
    };
    let annots: Vec<ObjectId> = array_of(d, dict, b"Annots")
        .iter()
        .filter_map(|o| o.as_reference().ok())
        .collect();
    for id in annots {
        if let Ok(a) = d.get_dictionary_mut(id) {
            a.remove(b"StructParent");
        }
    }
    if let Ok(dict) = d.get_dictionary_mut(page) {
        dict.remove(b"StructParents");
        if let Ok(Object::Array(list)) = dict.get_mut(b"Annots") {
            for o in list.iter_mut() {
                if let Object::Dictionary(a) = o {
                    a.remove(b"StructParent");
                }
            }
        }
        if dict.get(b"Tabs").and_then(Object::as_name).ok() == Some(b"S".as_slice()) {
            dict.remove(b"Tabs");
        }
    }
}

/// Campos de um PDF inserido entram no `/AcroForm` do documento (os
/// recursos padrão só quando ele não tem os seus).
fn merge_form(d: &mut lopdf::Document, form: &Dictionary) -> Result<(), EditError> {
    let fields: Vec<Object> = form
        .get(b"Fields")
        .ok()
        .and_then(|f| d.dereference(f).ok())
        .and_then(|(_, f)| f.as_array().ok())
        .cloned()
        .unwrap_or_default();
    if fields.is_empty() {
        return Ok(());
    }
    let catalog = catalog_id(d)?;
    if d.catalog().map_or(true, |c| !c.has(b"AcroForm")) {
        let mut new = Dictionary::new();
        new.set("Fields", Vec::<Object>::new());
        for key in [b"DR".as_slice(), b"DA", b"Q", b"NeedAppearances"] {
            if let Ok(v) = form.get(key) {
                new.set(key, v.clone());
            }
        }
        let id = d.add_object(new);
        d.get_dictionary_mut(catalog)
            .map_err(|_| EditError::Unsupported)?
            .set("AcroForm", id);
    }
    let target = dict_path(d, catalog, &[b"AcroForm"]).ok_or(EditError::Unsupported)?;
    match target.get(b"Fields").ok().cloned() {
        Some(Object::Reference(id)) => {
            if let Ok(Object::Array(list)) = d.get_object_mut(id) {
                list.extend(fields);
            }
        }
        Some(Object::Array(mut list)) => {
            list.extend(fields);
            target.set("Fields", list);
        }
        _ => target.set("Fields", fields),
    }
    // Fontes do `/DR` do inserido que o documento não tem (o `/DA` dos
    // campos inseridos as cita pelo nome).
    let fonts: Vec<(Vec<u8>, Object)> = form
        .get(b"DR")
        .ok()
        .and_then(|r| d.dereference(r).ok())
        .and_then(|(_, r)| r.as_dict().ok())
        .and_then(|r| r.get(b"Font").ok())
        .and_then(|f| d.dereference(f).ok())
        .and_then(|(_, f)| f.as_dict().ok())
        .map(|f| f.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    if fonts.is_empty() {
        return Ok(());
    }
    let form = dict_path(d, catalog, &[b"AcroForm"]).ok_or(EditError::Unsupported)?;
    if !form.has(b"DR") {
        form.set("DR", Dictionary::new());
    }
    let dr = dict_path(d, catalog, &[b"AcroForm", b"DR"]).ok_or(EditError::Unsupported)?;
    if !dr.has(b"Font") {
        dr.set("Font", Dictionary::new());
    }
    if let Some(target) = dict_path(d, catalog, &[b"AcroForm", b"DR", b"Font"]) {
        for (k, v) in fonts {
            if !target.has(&k) {
                target.set(k, v);
            }
        }
    }
    Ok(())
}

fn catalog_id(d: &lopdf::Document) -> Result<ObjectId, EditError> {
    d.trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(|_| EditError::Unsupported)
}

/// Dicionário no caminho `path` a partir do objeto `start`, siga ele
/// referências ou dicionários embutidos.
fn dict_path<'a>(
    d: &'a mut lopdf::Document,
    start: ObjectId,
    path: &[&[u8]],
) -> Option<&'a mut Dictionary> {
    let mut id = start;
    let mut inline: Vec<&[u8]> = Vec::new();
    {
        let mut cur: &Dictionary = d.get_dictionary(id).ok()?;
        for key in path {
            match cur.get(key).ok()? {
                Object::Reference(r) => {
                    id = *r;
                    inline.clear();
                    cur = d.get_dictionary(*r).ok()?;
                }
                Object::Dictionary(x) => {
                    inline.push(key);
                    cur = x;
                }
                _ => return None,
            }
        }
    }
    let mut cur = d.get_dictionary_mut(id).ok()?;
    for key in inline {
        cur = cur.get_mut(key).ok()?.as_dict_mut().ok()?;
    }
    Some(cur)
}

/// Lista resolvida (array direto ou por referência) na chave `key`.
fn array_of(d: &lopdf::Document, dict: &Dictionary, key: &[u8]) -> Vec<Object> {
    dict.get(key)
        .ok()
        .and_then(|o| d.dereference(o).ok())
        .and_then(|(_, o)| o.as_array().ok())
        .cloned()
        .unwrap_or_default()
}

fn reference(o: &Object) -> Option<ObjectId> {
    o.as_reference().ok()
}

fn subtype_is(dict: &Dictionary, name: &[u8]) -> bool {
    dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(name)
}

/// Chaves de campo que saem de um widget fundido quando ele ganha um irmão.
const FIELD_KEYS: [&[u8]; 13] = [
    b"T", b"TU", b"TM", b"FT", b"Ff", b"V", b"DV", b"Opt", b"TI", b"I", b"MaxLen", b"Lock", b"SV",
];
/// Chaves de texto variável que o campo também leva (os widgets ficam com as
/// suas).
const TEXT_KEYS: [&[u8]; 4] = [b"DA", b"Q", b"DS", b"RV"];

/// Cópia da página `from`: o mesmo conteúdo e recursos, anotações
/// copiadas (balões religados) e widgets como mais um widget do mesmo campo
/// (o valor aparece nas duas páginas).
fn copy_page(d: &mut lopdf::Document, from: ObjectId) -> Result<ObjectId, EditError> {
    let mut page = d
        .get_dictionary(from)
        .map_err(|_| EditError::Unsupported)?
        .clone();
    let id = d.new_object_id();
    let list = array_of(d, &page, b"Annots");
    let mut map: HashMap<ObjectId, ObjectId> = HashMap::new();
    for item in &list {
        if let Object::Reference(old) = item {
            if !map.contains_key(old) && d.objects.contains_key(old) {
                let new = d.new_object_id();
                map.insert(*old, new);
            }
        }
    }
    let relink = |dict: &mut Dictionary, map: &HashMap<ObjectId, ObjectId>| {
        dict.set("P", id);
        for key in [b"Popup".as_slice(), b"Parent", b"IRT"] {
            if let Ok(Object::Reference(r)) = dict.get(key) {
                if let Some(n) = map.get(r) {
                    dict.set(key, *n);
                }
            }
        }
    };
    let mut new_list = Vec::with_capacity(list.len());
    for item in list {
        match item {
            Object::Reference(old) => match map.get(&old) {
                Some(&new) => new_list.push(Object::Reference(new)),
                None => new_list.push(Object::Reference(old)),
            },
            Object::Dictionary(mut dict) => {
                if !subtype_is(&dict, b"Widget") {
                    relink(&mut dict, &map);
                }
                new_list.push(Object::Dictionary(dict));
            }
            other => new_list.push(other),
        }
    }
    let mut pairs: Vec<(ObjectId, ObjectId)> = map.iter().map(|(a, b)| (*a, *b)).collect();
    pairs.sort_unstable();
    for (old, new) in pairs {
        let obj = d.objects.get(&old).cloned().ok_or(EditError::Unsupported)?;
        let Object::Dictionary(mut dict) = obj else {
            d.objects.insert(new, obj);
            continue;
        };
        let widget = subtype_is(&dict, b"Widget");
        relink(&mut dict, &map);
        if widget {
            share_field(d, old, new, &mut dict)?;
        }
        d.objects.insert(new, Object::Dictionary(dict));
    }
    if !new_list.is_empty() {
        page.set("Annots", new_list);
    }
    page.remove(b"StructParents");
    page.remove(b"B");
    d.objects.insert(id, Object::Dictionary(page));
    Ok(id)
}

/// O widget copiado `new` (dicionário `dict`, ainda fora do documento)
/// vira mais um filho do campo do widget `old`; um widget fundido com o
/// campo é separado antes.
fn share_field(
    d: &mut lopdf::Document,
    old: ObjectId,
    new: ObjectId,
    dict: &mut Dictionary,
) -> Result<(), EditError> {
    let parent = dict.get(b"Parent").and_then(Object::as_reference).ok();
    if !dict.has(b"T") {
        if let Some(parent) = parent {
            add_kid(d, parent, new);
        }
        return Ok(());
    }
    // Campo fundido no widget: o campo vira um objeto à parte com os dois
    // widgets como filhos, no lugar onde o widget estava.
    let field_id = d.new_object_id();
    let mut field = Dictionary::new();
    for key in FIELD_KEYS {
        if let Ok(v) = dict.get(key) {
            field.set(key, v.clone());
        }
        dict.remove(key);
    }
    for key in TEXT_KEYS {
        if let Ok(v) = dict.get(key) {
            field.set(key, v.clone());
        }
    }
    if let Ok(o) = d.get_dictionary_mut(old) {
        for key in FIELD_KEYS {
            o.remove(key);
        }
        o.set("Parent", field_id);
    }
    dict.set("Parent", field_id);
    field.set("Kids", vec![Object::Reference(old), Object::Reference(new)]);
    if let Some(parent) = parent {
        field.set("Parent", parent);
    }
    d.objects.insert(field_id, Object::Dictionary(field));
    let catalog = catalog_id(d)?;
    match parent {
        // Campo com nome hierárquico: troca nos `/Kids` do pai.
        Some(parent) => swap_kid(d, parent, old, field_id),
        None => replace_in_list(d, catalog, b"Fields", old, field_id),
    }
    replace_in_list(d, catalog, b"CO", old, field_id);
    Ok(())
}

/// Troca `old` por `new` na lista `/AcroForm /<key>`.
fn replace_in_list(
    d: &mut lopdf::Document,
    catalog: ObjectId,
    key: &[u8],
    old: ObjectId,
    new: ObjectId,
) {
    let swap = |list: &mut Vec<Object>| {
        for o in list.iter_mut() {
            if o.as_reference().ok() == Some(old) {
                *o = Object::Reference(new);
            }
        }
    };
    let Some(form) = dict_path(d, catalog, &[b"AcroForm"]) else {
        return;
    };
    match form.get_mut(key) {
        Ok(Object::Array(list)) => swap(list),
        Ok(Object::Reference(r)) => {
            let r = *r;
            if let Ok(Object::Array(list)) = d.get_object_mut(r) {
                swap(list);
            }
        }
        _ => {}
    }
}

/// Troca `old` por `new` nos `/Kids` do campo `parent`.
fn swap_kid(d: &mut lopdf::Document, parent: ObjectId, old: ObjectId, new: ObjectId) {
    let swap = |list: &mut Vec<Object>| {
        for o in list.iter_mut() {
            if o.as_reference().ok() == Some(old) {
                *o = Object::Reference(new);
            }
        }
    };
    let Ok(field) = d.get_dictionary_mut(parent) else {
        return;
    };
    match field.get_mut(b"Kids") {
        Ok(Object::Array(list)) => swap(list),
        Ok(Object::Reference(r)) => {
            let r = *r;
            if let Ok(Object::Array(list)) = d.get_object_mut(r) {
                swap(list);
            }
        }
        _ => {}
    }
}

/// Acrescenta `kid` aos `/Kids` do campo `parent`.
fn add_kid(d: &mut lopdf::Document, parent: ObjectId, kid: ObjectId) {
    let Ok(field) = d.get_dictionary_mut(parent) else {
        return;
    };
    match field.get_mut(b"Kids") {
        Ok(Object::Array(list)) => list.push(Object::Reference(kid)),
        Ok(Object::Reference(r)) => {
            let r = *r;
            if let Ok(Object::Array(list)) = d.get_object_mut(r) {
                list.push(Object::Reference(kid));
            }
        }
        _ => field.set("Kids", vec![Object::Reference(kid)]),
    }
}

/// `/Rotate` da página (já materializado), em `0..360`. Aceita referência
/// indireta e número real; ausente, ilegível ou não finito vale 0.
fn current_rotation(d: &lopdf::Document, page: ObjectId) -> i64 {
    let Some(raw) = d
        .get_dictionary(page)
        .ok()
        .and_then(|p| p.get(b"Rotate").ok())
    else {
        return 0;
    };
    match d.dereference(raw).map(|(_, o)| o) {
        Ok(Object::Integer(n)) => n.rem_euclid(360),
        Ok(Object::Real(r)) if r.is_finite() => (f64::from(*r).round() as i64).rem_euclid(360),
        _ => 0,
    }
}

/// Fase 2: reescrita com a ordem final (`order`: base e quartos de volta),
/// o `/Rotate` somado e a limpeza das páginas que saíram (R27). `doc` é o
/// documento das bases (lido pelo `hayro`).
pub(crate) fn arrange(doc: &Document, order: &[(usize, u8)]) -> Result<Vec<u8>, EditError> {
    arrange_with(doc, order, false)
}

/// Na extração (`strip`), anexos, scripts e ação de abertura do documento
/// de origem não vão para a cópia; `/Info` e `/Metadata` ficam.
fn strip_active_content(d: &mut lopdf::Document) -> Result<(), EditError> {
    let catalog = d.catalog_mut().map_err(|_| EditError::Unsupported)?;
    for key in [b"AF".as_slice(), b"AA", b"OpenAction"] {
        catalog.remove(key);
    }
    let names = match catalog.get(b"Names") {
        Ok(Object::Reference(id)) => Some(*id),
        Ok(Object::Dictionary(_)) => None,
        _ => return Ok(()),
    };
    let dict = match names {
        Some(id) => d.get_dictionary_mut(id).ok(),
        None => d
            .catalog_mut()
            .ok()
            .and_then(|c| c.get_mut(b"Names").ok())
            .and_then(|o| o.as_dict_mut().ok()),
    };
    if let Some(dict) = dict {
        dict.remove(b"EmbeddedFiles");
        dict.remove(b"JavaScript");
    }
    Ok(())
}

fn arrange_with(doc: &Document, order: &[(usize, u8)], strip: bool) -> Result<Vec<u8>, EditError> {
    let mut d = load(doc)?;
    let pages = lopdf_pages(doc, &d)?;
    let mut kept = Vec::with_capacity(order.len());
    let mut seen = HashSet::with_capacity(order.len());
    for &(b, q) in order {
        let id = *pages.get(b).ok_or(EditError::PageOutOfRange(b))?;
        if !seen.insert(id) {
            return Err(EditError::Unsupported);
        }
        materialize(&mut d, id)?;
        if q % 4 != 0 {
            let current = current_rotation(&d, id);
            let dict = d
                .get_dictionary_mut(id)
                .map_err(|_| EditError::Unsupported)?;
            dict.set("Rotate", (current + 90 * i64::from(q % 4)).rem_euclid(360));
        }
        kept.push(id);
    }
    if kept.is_empty() {
        return Err(EditError::Invalid("no pages left"));
    }
    let deleted: HashSet<ObjectId> = pages
        .iter()
        .copied()
        .filter(|p| !seen.contains(p))
        .collect();
    let same_order = order.iter().map(|o| o.0).eq(0..pages.len());
    set_tree(&mut d, &kept)?;
    if !deleted.is_empty() {
        clean(&mut d, &deleted, &kept)?;
    }
    if !same_order {
        // Estrutura de acessibilidade, artigos e rótulos de página citam as
        // páginas pela posição ou pelo objeto: ficariam errados.
        let catalog = d.catalog_mut().map_err(|_| EditError::Unsupported)?;
        for key in [
            b"StructTreeRoot".as_slice(),
            b"MarkInfo",
            b"Threads",
            b"PageLabels",
        ] {
            catalog.remove(key);
        }
        for &id in &kept {
            if let Ok(dict) = d.get_dictionary_mut(id) {
                dict.remove(b"StructParents");
                dict.remove(b"B");
            }
        }
    }
    if strip {
        strip_active_content(&mut d)?;
    }
    let out = save(d)?;
    super::verify(doc, &out, kept.len(), &[])?;
    Ok(out)
}

/// Página do destino (array, dicionário com `/D` ou nome).
fn dest_page(
    d: &lopdf::Document,
    dest: &Object,
    named: &HashMap<Vec<u8>, Object>,
    depth: usize,
) -> Option<ObjectId> {
    if depth > 4 {
        return None;
    }
    let (_, dest) = d.dereference(dest).ok()?;
    match dest {
        Object::Array(a) => a.first()?.as_reference().ok(),
        Object::Dictionary(dict) => dest_page(d, dict.get(b"D").ok()?, named, depth + 1),
        Object::Name(n) | Object::String(n, _) => dest_page(d, named.get(n)?, named, depth + 1),
        _ => None,
    }
}

/// Destino de um dicionário com `/Dest` ou ação `/A` do tipo `GoTo`.
fn target(
    d: &lopdf::Document,
    dict: &Dictionary,
    named: &HashMap<Vec<u8>, Object>,
) -> Option<ObjectId> {
    if let Ok(dest) = dict.get(b"Dest") {
        return dest_page(d, dest, named, 0);
    }
    let (_, action) = d.dereference(dict.get(b"A").ok()?).ok()?;
    let action = action.as_dict().ok()?;
    if action.get(b"S").and_then(Object::as_name).ok() != Some(b"GoTo".as_slice()) {
        return None;
    }
    dest_page(d, action.get(b"D").ok()?, named, 0)
}

/// Destinos nomeados: `/Dests` do catálogo e a árvore `/Names /Dests`.
fn named_dests(d: &lopdf::Document) -> HashMap<Vec<u8>, Object> {
    let mut out = HashMap::new();
    let Ok(catalog) = d.catalog() else {
        return out;
    };
    if let Some(dests) = catalog
        .get(b"Dests")
        .ok()
        .and_then(|o| d.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
    {
        for (k, v) in dests.iter() {
            out.insert(k.clone(), v.clone());
        }
    }
    let root = catalog
        .get(b"Names")
        .ok()
        .and_then(|o| d.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
        .and_then(|n| n.get(b"Dests").ok())
        .and_then(|o| d.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok());
    let mut stack: Vec<(&Dictionary, usize)> = root.into_iter().map(|r| (r, 0)).collect();
    let mut seen = HashSet::new();
    let mut budget = MAX_NODES;
    while let Some((node, depth)) = stack.pop() {
        if budget == 0 {
            break;
        }
        budget -= 1;
        if let Some(names) = node
            .get(b"Names")
            .ok()
            .and_then(|o| d.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok())
        {
            for pair in names.chunks(2) {
                if let [Object::String(k, _), v] = pair {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        for kid in array_of(d, node, b"Kids") {
            if let Object::Reference(id) = kid {
                if seen.insert(id) {
                    if let Ok(k) = d.get_dictionary(id) {
                        stack.push((k, depth + 1));
                    }
                }
            }
        }
    }
    out
}

/// Limpeza do que apontava para as páginas excluídas (R27): itens do
/// sumário (os filhos sobem para o lugar), destino de links (a anotação
/// fica, sem ação, para não mudar as posições da lista), destinos nomeados,
/// ação de abertura e widgets dos campos.
fn clean(
    d: &mut lopdf::Document,
    deleted: &HashSet<ObjectId>,
    kept: &[ObjectId],
) -> Result<(), EditError> {
    let catalog = catalog_id(d)?;
    let named = named_dests(d);
    let dead = |d: &lopdf::Document, dict: &Dictionary| {
        target(d, dict, &named).is_some_and(|p| deleted.contains(&p))
    };
    // Sumário.
    let outline_root = d
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Outlines").ok())
        .and_then(reference);
    if let Some(root) = outline_root {
        let first = d
            .get_dictionary(root)
            .ok()
            .and_then(|r| r.get(b"First").ok())
            .and_then(reference);
        let mut seen = HashSet::new();
        let mut budget = MAX_NODES;
        let items = read_items(d, first, &mut seen, &mut budget, 0);
        let mut changed = false;
        let items = prune_items(d, items, &dead, &mut changed);
        if changed {
            let total = link_items(d, root, &items);
            if let Ok(r) = d.get_dictionary_mut(root) {
                if items.is_empty() {
                    r.remove(b"First");
                    r.remove(b"Last");
                    r.remove(b"Count");
                } else {
                    r.set("Count", total);
                }
            }
        }
    }
    // Links das páginas que ficam.
    for &page in kept {
        let Ok(dict) = d.get_dictionary(page) else {
            continue;
        };
        let list = array_of(d, dict, b"Annots");
        let mut inline_changed = false;
        let mut new_list = list.clone();
        for item in new_list.iter_mut() {
            match item {
                Object::Reference(id) => {
                    let id = *id;
                    let kill = d
                        .get_dictionary(id)
                        .is_ok_and(|a| subtype_is(a, b"Link") && dead(d, a));
                    if kill {
                        if let Ok(a) = d.get_dictionary_mut(id) {
                            a.remove(b"Dest");
                            a.remove(b"A");
                        }
                    }
                }
                Object::Dictionary(a) if subtype_is(a, b"Link") && dead(d, a) => {
                    a.remove(b"Dest");
                    a.remove(b"A");
                    inline_changed = true;
                }
                _ => {}
            }
        }
        if inline_changed {
            if let Ok(dict) = d.get_dictionary_mut(page) {
                dict.set("Annots", new_list);
            }
        }
    }
    // Ação de abertura.
    let open_dead = d
        .catalog()
        .ok()
        .and_then(|c| c.get(b"OpenAction").ok())
        .is_some_and(|o| match d.dereference(o) {
            Ok((_, Object::Array(_))) => {
                dest_page(d, o, &named, 0).is_some_and(|p| deleted.contains(&p))
            }
            Ok((_, Object::Dictionary(a))) => {
                let mut probe = Dictionary::new();
                probe.set("A", Object::Dictionary(a.clone()));
                dead(d, &probe)
            }
            _ => false,
        });
    if open_dead {
        if let Ok(c) = d.catalog_mut() {
            c.remove(b"OpenAction");
        }
    }
    // Destinos nomeados.
    let gone: HashSet<Vec<u8>> = named
        .iter()
        .filter(|(_, v)| dest_page(d, v, &named, 0).is_some_and(|p| deleted.contains(&p)))
        .map(|(k, _)| k.clone())
        .collect();
    if !gone.is_empty() {
        if let Some(dests) = dict_path(d, catalog, &[b"Dests"]) {
            let keys: Vec<Vec<u8>> = dests.iter().map(|(k, _)| k.clone()).collect();
            for k in keys {
                if gone.contains(&k) {
                    dests.remove(&k);
                }
            }
        }
        prune_name_tree(d, catalog, &gone);
    }
    // Campos: widgets das páginas excluídas saem da árvore.
    let mut widgets = HashSet::new();
    for &page in deleted {
        let Ok(dict) = d.get_dictionary(page) else {
            continue;
        };
        for item in array_of(d, dict, b"Annots") {
            if let Object::Reference(id) = item {
                if d.get_dictionary(id).is_ok_and(|a| subtype_is(a, b"Widget")) {
                    widgets.insert(id);
                }
            }
        }
    }
    if !widgets.is_empty() {
        prune_form(d, catalog, &widgets);
    }
    Ok(())
}

struct Item {
    id: ObjectId,
    kids: Vec<Item>,
}

fn read_items(
    d: &lopdf::Document,
    first: Option<ObjectId>,
    seen: &mut HashSet<ObjectId>,
    budget: &mut usize,
    depth: usize,
) -> Vec<Item> {
    let mut out = Vec::new();
    let mut cur = first;
    while let Some(id) = cur {
        if *budget == 0 || !seen.insert(id) {
            break;
        }
        *budget -= 1;
        let Ok(dict) = d.get_dictionary(id) else {
            break;
        };
        let child = dict.get(b"First").ok().and_then(reference);
        cur = dict.get(b"Next").ok().and_then(reference);
        let kids = if depth < MAX_DEPTH {
            read_items(d, child, seen, budget, depth + 1)
        } else {
            Vec::new()
        };
        out.push(Item { id, kids });
    }
    out
}

/// Itens que apontam para página excluída saem; os filhos sobem.
fn prune_items(
    d: &lopdf::Document,
    items: Vec<Item>,
    dead: &dyn Fn(&lopdf::Document, &Dictionary) -> bool,
    changed: &mut bool,
) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    for mut item in items {
        item.kids = prune_items(d, std::mem::take(&mut item.kids), dead, changed);
        if d.get_dictionary(item.id).is_ok_and(|dict| dead(d, dict)) {
            *changed = true;
            out.extend(item.kids);
        } else {
            out.push(item);
        }
    }
    out
}

/// Refaz os elos (`/Parent`, `/Prev`, `/Next`, `/First`, `/Last`,
/// `/Count`) e devolve quantos itens ficam visíveis abaixo de `parent`.
fn link_items(d: &mut lopdf::Document, parent: ObjectId, items: &[Item]) -> i64 {
    let mut visible = items.len() as i64;
    for (i, item) in items.iter().enumerate() {
        let open = d
            .get_dictionary(item.id)
            .ok()
            .and_then(|x| x.get(b"Count").and_then(Object::as_i64).ok())
            .is_some_and(|c| c > 0);
        let below = link_items(d, item.id, &item.kids);
        if open {
            visible += below;
        }
        let Ok(dict) = d.get_dictionary_mut(item.id) else {
            continue;
        };
        dict.set("Parent", parent);
        match i.checked_sub(1).and_then(|p| items.get(p)) {
            Some(prev) => dict.set("Prev", prev.id),
            None => {
                dict.remove(b"Prev");
            }
        }
        match items.get(i + 1) {
            Some(next) => dict.set("Next", next.id),
            None => {
                dict.remove(b"Next");
            }
        }
        if let (Some(first), Some(last)) = (item.kids.first(), item.kids.last()) {
            dict.set("First", first.id);
            dict.set("Last", last.id);
            dict.set("Count", if open { below } else { -below });
        } else {
            dict.remove(b"First");
            dict.remove(b"Last");
            dict.remove(b"Count");
        }
    }
    if let Ok(dict) = d.get_dictionary_mut(parent) {
        if let (Some(first), Some(last)) = (items.first(), items.last()) {
            dict.set("First", first.id);
            dict.set("Last", last.id);
        }
    }
    visible
}

/// Tira da árvore `/Names /Dests` os nomes de `gone`.
fn prune_name_tree(d: &mut lopdf::Document, catalog: ObjectId, gone: &HashSet<Vec<u8>>) {
    let prune = |node: &mut Dictionary| -> Vec<ObjectId> {
        if let Ok(Object::Array(names)) = node.get_mut(b"Names") {
            let mut out = Vec::with_capacity(names.len());
            for pair in names.chunks(2) {
                if let [Object::String(k, _), _] = pair {
                    if gone.contains(k) {
                        continue;
                    }
                }
                out.extend(pair.iter().cloned());
            }
            *names = out;
        }
        match node.get(b"Kids") {
            Ok(Object::Array(kids)) => kids.iter().filter_map(|k| k.as_reference().ok()).collect(),
            _ => Vec::new(),
        }
    };
    let Some(root) = dict_path(d, catalog, &[b"Names", b"Dests"]) else {
        return;
    };
    let mut stack: Vec<(ObjectId, usize)> = prune(root).into_iter().map(|k| (k, 1)).collect();
    let mut seen = HashSet::new();
    let mut budget = MAX_NODES;
    while let Some((id, depth)) = stack.pop() {
        if budget == 0 || depth > MAX_DEPTH || !seen.insert(id) {
            continue;
        }
        budget -= 1;
        if let Ok(node) = d.get_dictionary_mut(id) {
            stack.extend(prune(node).into_iter().map(|k| (k, depth + 1)));
        }
    }
}

/// Tira os `widgets` da árvore de campos; campo que fica sem filhos sai
/// também, e a ordem de cálculo (`/CO`) acompanha.
fn prune_form(d: &mut lopdf::Document, catalog: ObjectId, widgets: &HashSet<ObjectId>) {
    let Some(form) = dict_path(d, catalog, &[b"AcroForm"]) else {
        return;
    };
    let form = form.clone();
    let mut removed: HashSet<ObjectId> = widgets.clone();
    let mut budget = MAX_NODES;
    let fields = array_of(d, &form, b"Fields");
    let fields = prune_fields(d, fields, &mut removed, &mut budget, 0);
    let co: Vec<Object> = array_of(d, &form, b"CO")
        .into_iter()
        .filter(|o| o.as_reference().map_or(true, |id| !removed.contains(&id)))
        .collect();
    if let Some(form) = dict_path(d, catalog, &[b"AcroForm"]) {
        form.set("Fields", fields);
        if form.has(b"CO") {
            form.set("CO", co);
        }
    }
}

fn prune_fields(
    d: &mut lopdf::Document,
    list: Vec<Object>,
    removed: &mut HashSet<ObjectId>,
    budget: &mut usize,
    depth: usize,
) -> Vec<Object> {
    let mut out = Vec::with_capacity(list.len());
    for o in list {
        let Object::Reference(id) = o else {
            out.push(o);
            continue;
        };
        if removed.contains(&id) {
            continue;
        }
        if *budget == 0 || depth >= MAX_DEPTH {
            out.push(o);
            continue;
        }
        *budget -= 1;
        let Ok(dict) = d.get_dictionary(id) else {
            out.push(o);
            continue;
        };
        let kids = array_of(d, dict, b"Kids");
        if !kids.is_empty() {
            let before = kids.len();
            let kids = prune_fields(d, kids, removed, budget, depth + 1);
            if kids.is_empty() {
                removed.insert(id);
                continue;
            }
            if kids.len() != before {
                if let Ok(dict) = d.get_dictionary_mut(id) {
                    dict.set("Kids", kids);
                }
            }
        }
        out.push(o);
    }
    out
}

/// Bytes das páginas `pages` (posições do documento mostrado), na ordem
/// do documento, como um PDF novo (R25), com a proteção do original (spec
/// 46 R15).
pub fn extract(doc: &Document, pages: &[usize]) -> Result<Vec<u8>, EditError> {
    super::require(doc, crate::Perm::Assemble)?;
    let sel = selection(pages, doc.page_count())?;
    let order: Vec<(usize, u8)> = sel.into_iter().map(|p| (p, 0)).collect();
    arrange_with(doc, &order, true)
}

/// Um PDF com as páginas de `docs`, na ordem (R26), sem proteção (spec 46
/// R20). Um PDF protegido entra só se o `/P` dele deixa copiar e montar
/// páginas (ou se foi liberado como dono).
pub fn merge(docs: &[Document]) -> Result<Vec<u8>, EditError> {
    let (first, rest) = docs.split_first().ok_or(EditError::Invalid("source"))?;
    for doc in docs {
        super::require_source(doc)?;
    }
    let out = merge_keeping(first, rest)?;
    if first.protection().is_some() {
        return super::protect::strip(first, out);
    }
    Ok(out)
}

fn merge_keeping(first: &Document, rest: &[Document]) -> Result<Vec<u8>, EditError> {
    let mut at = first.page_count();
    let mut ops = Vec::with_capacity(rest.len());
    for (source, doc) in rest.iter().enumerate() {
        ops.push(Op::InsertPages { at, source });
        at += doc.page_count();
    }
    super::build_with(first, rest, &ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes(n: usize) -> Vec<(f32, f32)> {
        vec![(200.0, 300.0); n]
    }

    #[test]
    fn plan_follows_positions() {
        let ops = vec![
            Op::RotatePages {
                pages: vec![0],
                quarters: 1,
            },
            Op::MovePages {
                pages: vec![0],
                to: 2,
            },
            Op::Cover {
                page: 2,
                rect: super::super::Rect {
                    x: 1.0,
                    y: 1.0,
                    w: 2.0,
                    h: 2.0,
                },
                color: super::super::Rgb {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                },
            },
            Op::DeletePages { pages: vec![0] },
        ];
        let p = plan(&ops, &sizes(3), &[]).unwrap();
        assert_eq!(p.order, vec![(2, 0), (0, 1)]);
        assert_eq!(p.ops.len(), 1);
        assert_eq!(p.ops[0].0.page(), Some(0));
        assert_eq!(p.ops[0].1, 1);
    }

    #[test]
    fn duplicate_replays_earlier_content() {
        let cover = |page| Op::Cover {
            page,
            rect: super::super::Rect {
                x: 1.0,
                y: 1.0,
                w: 2.0,
                h: 2.0,
            },
            color: super::super::Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
            },
        };
        let ops = vec![cover(1), Op::DuplicatePages { pages: vec![0, 1] }, cover(3)];
        let p = plan(&ops, &sizes(2), &[]).unwrap();
        // Ordem: 0, cópia de 0, 1, cópia de 1.
        assert_eq!(
            p.order.iter().map(|o| o.0).collect::<Vec<_>>(),
            vec![0, 3, 1, 2]
        );
        assert_eq!(p.extras, vec![Extra::Copy { of: 1 }, Extra::Copy { of: 0 }]);
        let pages: Vec<_> = p.ops.iter().map(|o| o.0.page().unwrap()).collect();
        assert_eq!(pages, vec![1, 2, 2]);
    }

    #[test]
    fn plan_refusals() {
        let bad = |ops: Vec<Op>| plan(&ops, &sizes(2), &[]).unwrap_err();
        assert_eq!(
            bad(vec![Op::DeletePages { pages: vec![0, 1] }]),
            EditError::Invalid("no pages left")
        );
        assert_eq!(
            bad(vec![Op::DeletePages { pages: vec![2] }]),
            EditError::PageOutOfRange(2)
        );
        assert_eq!(
            bad(vec![Op::DeletePages { pages: vec![] }]),
            EditError::Invalid("page selection")
        );
        assert_eq!(
            bad(vec![Op::RotatePages {
                pages: vec![0],
                quarters: 4
            }]),
            EditError::Invalid("rotation")
        );
        assert_eq!(
            bad(vec![Op::MovePages {
                pages: vec![0],
                to: 2
            }]),
            EditError::PageOutOfRange(2)
        );
        assert_eq!(
            bad(vec![Op::InsertBlank {
                at: 0,
                width: 0.0,
                height: 10.0
            }]),
            EditError::Invalid("page size")
        );
        assert_eq!(
            bad(vec![Op::InsertPages { at: 0, source: 0 }]),
            EditError::Invalid("source")
        );
        // Depois de excluir, a posição 1 já não existe.
        assert_eq!(
            bad(vec![
                Op::DeletePages { pages: vec![0] },
                Op::DeleteAnnotation { page: 1, index: 0 }
            ]),
            EditError::PageOutOfRange(1)
        );
    }
}
