//! Pacote OPC (zip): leitura com limites, relações e caminhos das partes.

use std::io::{Cursor, Read};

use quick_xml::events::Event;
use quick_xml::Reader;
use zip::ZipArchive;

use crate::error::{corrupt, Error};
use crate::xml::attr;

/// Assinatura de contêiner OLE/CFB: `.xlsx` cifrado por senha (ou `.xls`).
const OLE_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

pub(crate) struct Package<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    /// Bytes ainda permitidos de descompactar nesta abertura.
    budget: u64,
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8], limit: u64) -> Result<Package<'a>, Error> {
        if bytes.starts_with(&OLE_MAGIC) {
            return Err(Error::Encrypted);
        }
        if !bytes.starts_with(b"PK") {
            return Err(Error::NotXlsx);
        }
        let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Error::NotXlsx)?;
        // Primeiro o tamanho declarado; a leitura confere o real (zip-bomba).
        let mut declared = 0u64;
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i).map_err(corrupt)?;
            declared = declared.saturating_add(f.size());
        }
        if declared > limit {
            return Err(Error::TooLarge);
        }
        Ok(Package { zip, budget: limit })
    }

    /// Nomes das partes, na ordem do zip.
    pub fn names(&self) -> Vec<String> {
        self.zip
            .file_names()
            .flatten()
            .map(|n| n.to_string())
            .collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.zip.index_for_name(name).is_some()
    }

    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, Error> {
        let f = self
            .zip
            .by_name(name)
            .map_err(|e| corrupt(format!("{name}: {e}")))?;
        // Reserva limitada: o tamanho declarado pode mentir.
        let mut v = Vec::with_capacity(f.size().min(self.budget).min(1 << 24) as usize);
        let n = f
            .take(self.budget.saturating_add(1))
            .read_to_end(&mut v)
            .map_err(|e| corrupt(format!("{name}: {e}")))? as u64;
        if n > self.budget {
            return Err(Error::TooLarge);
        }
        self.budget -= n;
        Ok(v)
    }
}

/// Uma relação de `.rels` com o alvo já resolvido para o caminho no pacote.
#[derive(Debug, Clone)]
pub(crate) struct Rel {
    pub id: String,
    pub kind: String,
    pub target: String,
    /// `TargetMode="External"`: `target` é o endereço como está, nunca lido.
    pub external: bool,
}

/// `xl/workbook.xml` → `xl/_rels/workbook.xml.rels`.
pub(crate) fn rels_name(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

pub(crate) fn dir_of(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |(d, _)| d)
}

/// Resolve `Target` relativo à pasta da parte de origem.
pub(crate) fn resolve(base_dir: &str, target: &str) -> String {
    let (mut parts, target) = match target.strip_prefix('/') {
        Some(abs) => (Vec::new(), abs),
        None => (
            base_dir
                .split('/')
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>(),
            target,
        ),
    };
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// Relações internas (as externas, `TargetMode="External"`, nunca são seguidas).
pub(crate) fn parse_rels(xml: &[u8], base_dir: &str) -> Result<Vec<Rel>, Error> {
    rels(xml, base_dir, false)
}

/// Relações internas e externas. As externas vêm só como texto (endereço de
/// link), para a pessoa abrir; o crate nunca as segue (spec 50 R21).
pub(crate) fn parse_rels_with_external(xml: &[u8], base_dir: &str) -> Result<Vec<Rel>, Error> {
    rels(xml, base_dir, true)
}

fn rels(xml: &[u8], base_dir: &str, keep_external: bool) -> Result<Vec<Rel>, Error> {
    let mut v = Vec::new();
    let mut rd = Reader::from_reader(xml);
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Empty(e) | Event::Start(e) if e.local_name().as_ref() == "Relationship" => {
                let external = attr(&e, "TargetMode").as_deref() == Some("External");
                if external && !keep_external {
                    continue;
                }
                let raw = attr(&e, "Target").unwrap_or_default();
                v.push(Rel {
                    id: attr(&e, "Id").unwrap_or_default(),
                    kind: attr(&e, "Type").unwrap_or_default(),
                    target: if external {
                        raw
                    } else {
                        resolve(base_dir, &raw)
                    },
                    external,
                });
            }
            Event::Eof => return Ok(v),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_targets() {
        assert_eq!(
            resolve("xl", "worksheets/sheet1.xml"),
            "xl/worksheets/sheet1.xml"
        );
        assert_eq!(
            resolve("xl", "/xl/sharedStrings.xml"),
            "xl/sharedStrings.xml"
        );
        assert_eq!(
            resolve("xl/worksheets", "../drawings/d1.xml"),
            "xl/drawings/d1.xml"
        );
        assert_eq!(resolve("", "xl/workbook.xml"), "xl/workbook.xml");
        assert_eq!(rels_name("xl/workbook.xml"), "xl/_rels/workbook.xml.rels");
        assert_eq!(rels_name("workbook.xml"), "_rels/workbook.xml.rels");
    }
}
