//! `styles.xml`: padrões do documento e estilos com herança (`basedOn`).

use std::collections::HashMap;

use quick_xml::events::Event;
use quick_xml::Reader;

use super::model::{Align, Borders, StyleInfo, StyleKind};
use super::props::{borders, children, local, num, on_off, skip, twips, PPr, RPr};
use crate::error::{corrupt, Error};
use crate::xml::attr;

/// Herança mais funda que isso é tratada como ciclo.
const MAX_CHAIN: usize = 32;

#[derive(Debug, Clone)]
pub(crate) struct Style {
    pub info: StyleInfo,
    pub based_on: Option<String>,
    pub ppr: PPr,
    pub rpr: RPr,
    pub tbl_borders: Option<Borders>,
    pub tbl_align: Option<Align>,
    pub tbl_indent: Option<i32>,
    pub tbl_cell_mar: CellMar,
}

/// Formatação de tabela vinda do estilo.
#[derive(Debug, Clone, Default)]
pub(crate) struct TableStyle {
    pub ppr: PPr,
    pub rpr: RPr,
    pub borders: Borders,
    pub align: Option<Align>,
    pub indent: Option<i32>,
    pub cell_margins: CellMar,
}

#[derive(Debug, Default)]
pub(crate) struct Styles {
    map: HashMap<String, Style>,
    order: Vec<String>,
    pub default_rpr: RPr,
    pub default_ppr: PPr,
    default_para: Option<String>,
    default_table: Option<String>,
}

impl Styles {
    pub fn parse(xml: &[u8]) -> Result<Styles, Error> {
        let mut s = Styles::default();
        let mut rd = Reader::from_reader(xml);
        loop {
            match rd.read_event().map_err(corrupt)? {
                Event::Start(e) => match e.local_name().as_ref() {
                    "styles" => {}
                    "docDefaults" => {
                        children(&mut rd, |rd, e, open| {
                            if !open {
                                return Ok(());
                            }
                            match local(e).as_str() {
                                "rPrDefault" => children(rd, |rd, e, open| {
                                    if local(e) == "rPr" {
                                        s.default_rpr = RPr::parse(rd, open)?;
                                    } else if open {
                                        skip(rd)?;
                                    }
                                    Ok(())
                                }),
                                "pPrDefault" => children(rd, |rd, e, open| {
                                    if local(e) == "pPr" {
                                        s.default_ppr = PPr::parse(rd, open, None)?;
                                    } else if open {
                                        skip(rd)?;
                                    }
                                    Ok(())
                                }),
                                _ => skip(rd),
                            }
                        })?;
                    }
                    "style" => {
                        let st = parse_style(&mut rd, &e.into_owned(), true)?;
                        s.add(st);
                    }
                    _ => skip(&mut rd)?,
                },
                Event::Empty(e) if e.local_name().as_ref() == "style" => {
                    let mut dummy = Reader::from_reader("".as_bytes());
                    let st = parse_style(&mut dummy, &e.into_owned(), false)?;
                    s.add(st);
                }
                Event::Eof => return Ok(s),
                _ => {}
            }
        }
    }

    fn add(&mut self, (st, is_default): (Style, bool)) {
        if is_default {
            match st.info.kind {
                StyleKind::Paragraph if self.default_para.is_none() => {
                    self.default_para = Some(st.info.id.clone())
                }
                StyleKind::Table if self.default_table.is_none() => {
                    self.default_table = Some(st.info.id.clone())
                }
                _ => {}
            }
        }
        if !self.map.contains_key(&st.info.id) {
            self.order.push(st.info.id.clone());
        }
        self.map.insert(st.info.id.clone(), st);
    }

    pub fn get(&self, id: &str) -> Option<&Style> {
        self.map.get(id)
    }

    /// Estilos na ordem do arquivo.
    pub fn list(&self) -> Vec<StyleInfo> {
        self.order
            .iter()
            .filter_map(|id| self.map.get(id))
            .map(|s| s.info.clone())
            .collect()
    }

    /// O estilo de parágrafo efetivo: o pedido, se existir e for de
    /// parágrafo; senão o padrão.
    pub fn para_id<'s>(&'s self, id: Option<&'s str>) -> Option<&'s str> {
        match id.and_then(|i| self.map.get(i)) {
            Some(s) if s.info.kind == StyleKind::Paragraph => Some(s.info.id.as_str()),
            _ => self.default_para.as_deref(),
        }
    }

    pub fn default_table(&self) -> Option<&str> {
        self.default_table.as_deref()
    }

    /// Cadeia `basedOn` da raiz ao estilo pedido, sem ciclos.
    fn chain(&self, id: &str, kind: StyleKind) -> Vec<&Style> {
        let mut v: Vec<&Style> = Vec::new();
        let mut cur = Some(id);
        while let Some(i) = cur {
            let Some(s) = self.map.get(i) else { break };
            if s.info.kind != kind || v.len() >= MAX_CHAIN || v.iter().any(|x| x.info.id == i) {
                break;
            }
            v.push(s);
            cur = s.based_on.as_deref();
        }
        v.reverse();
        v
    }

    /// `pPr` e `rPr` somados de um estilo de parágrafo (sem os padrões).
    pub fn para(&self, id: &str) -> (PPr, RPr) {
        let mut p = PPr::default();
        let mut r = RPr::default();
        for s in self.chain(id, StyleKind::Paragraph) {
            p.merge(&s.ppr);
            r.merge(&s.rpr);
        }
        (p, r)
    }

    pub fn character(&self, id: &str) -> RPr {
        let mut r = RPr::default();
        for s in self.chain(id, StyleKind::Character) {
            r.merge(&s.rpr);
        }
        r
    }

    pub fn table(&self, id: &str) -> TableStyle {
        let mut t = TableStyle::default();
        for s in self.chain(id, StyleKind::Table) {
            t.ppr.merge(&s.ppr);
            t.rpr.merge(&s.rpr);
            if let Some(b) = &s.tbl_borders {
                t.borders = b.clone();
            }
            if s.tbl_align.is_some() {
                t.align = s.tbl_align;
            }
            if s.tbl_indent.is_some() {
                t.indent = s.tbl_indent;
            }
            t.cell_margins = (
                s.tbl_cell_mar.0.or(t.cell_margins.0),
                s.tbl_cell_mar.1.or(t.cell_margins.1),
            );
        }
        t
    }

    /// `numId` de um estilo de numeração (`numStyleLink`).
    pub fn numbering_num_id(&self, id: &str) -> Option<u32> {
        self.chain(id, StyleKind::Numbering)
            .iter()
            .rev()
            .find_map(|s| s.ppr.num.and_then(|n| n.num_id))
    }
}

fn parse_style(
    rd: &mut Reader<&[u8]>,
    e: &quick_xml::events::BytesStart,
    open: bool,
) -> Result<(Style, bool), Error> {
    let kind = match attr(e, "type").as_deref() {
        Some("character") => StyleKind::Character,
        Some("table") => StyleKind::Table,
        Some("numbering") => StyleKind::Numbering,
        _ => StyleKind::Paragraph,
    };
    let id = attr(e, "styleId").unwrap_or_default();
    let is_default = attr(e, "default").is_some_and(|v| v == "1" || v == "true");
    let mut st = Style {
        info: StyleInfo {
            name: id.clone(),
            id,
            kind,
            priority: None,
            hidden: false,
            quick: false,
            next: None,
        },
        based_on: None,
        ppr: PPr::default(),
        rpr: RPr::default(),
        tbl_borders: None,
        tbl_align: None,
        tbl_indent: None,
        tbl_cell_mar: (None, None),
    };
    if open {
        children(rd, |rd, c, open| {
            match local(c).as_str() {
                "name" => {
                    if let Some(n) = attr(c, "val") {
                        st.info.name = n;
                    }
                }
                "basedOn" => st.based_on = attr(c, "val"),
                "next" => st.info.next = attr(c, "val"),
                "uiPriority" => st.info.priority = num(c, "val"),
                "semiHidden" | "hidden" => st.info.hidden = on_off(c),
                "qFormat" => st.info.quick = on_off(c),
                "pPr" => {
                    st.ppr = PPr::parse(rd, open, None)?;
                    return Ok(());
                }
                "rPr" => {
                    st.rpr = RPr::parse(rd, open)?;
                    return Ok(());
                }
                "tblPr" if open => {
                    children(rd, |rd, t, open| {
                        match local(t).as_str() {
                            "tblBorders" => {
                                let mut b = Borders::default();
                                borders(rd, open, &mut b)?;
                                st.tbl_borders = Some(b);
                                return Ok(());
                            }
                            "jc" => {
                                st.tbl_align = Some(match attr(t, "val").as_deref() {
                                    Some("center") => Align::Center,
                                    Some("right" | "end") => Align::Right,
                                    _ => Align::Left,
                                })
                            }
                            "tblInd" => st.tbl_indent = twips(t, "w"),
                            "tblCellMar" if open => {
                                st.tbl_cell_mar = cell_margins(rd)?;
                                return Ok(());
                            }
                            _ => {}
                        }
                        if open {
                            skip(rd)?;
                        }
                        Ok(())
                    })?;
                    return Ok(());
                }
                _ => {}
            }
            if open {
                skip(rd)?;
            }
            Ok(())
        })?;
    }
    Ok((st, is_default))
}

/// Margens internas das células à esquerda e à direita (twips), cada lado
/// só se o arquivo diz.
pub(crate) type CellMar = (Option<u32>, Option<u32>);

/// `w:tblCellMar`: esquerda e direita em twips; `nil` é zero e porcentagem
/// fica de fora (vale a herdada).
pub(crate) fn cell_margins(rd: &mut Reader<&[u8]>) -> Result<CellMar, Error> {
    let (mut l, mut r) = (None, None);
    children(rd, |rd, c, open| {
        let v = match attr(c, "type").as_deref() {
            Some("nil") => Some(0),
            Some("pct" | "auto") => None,
            _ => twips(c, "w").map(|v| v.clamp(0, 31_680) as u32),
        };
        match local(c).as_str() {
            "left" | "start" => l = v.or(l),
            "right" | "end" => r = v.or(r),
            _ => {}
        }
        if open {
            skip(rd)?;
        }
        Ok(())
    })?;
    Ok((l, r))
}
