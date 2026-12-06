//! Fontes instaladas no sistema (spec 50 R5; a etapa 5 usa as mesmas
//! pastas para o PDF). Lê só o diretório de tabelas e a tabela `name` de
//! cada arquivo (`.ttf`, `.otf`, `.ttc`, `.otc`), sem carregar a fonte toda.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Pastas de fontes do sistema e do usuário.
pub fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        dirs.push(PathBuf::from(windir).join("Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Microsoft\\Windows\\Fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".local/share/fonts"));
        }
    }
    dirs
}

/// Famílias das fontes nas pastas (e subpastas, até 4 níveis), sem
/// repetição, em ordem alfabética. Arquivos que não abrem são ignorados.
/// Nomes que começam com `.` (fontes internas do macOS) ficam de fora.
pub fn families(dirs: &[PathBuf]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for d in dirs {
        walk(d, 0, &mut out);
    }
    let mut v: Vec<String> = out.into_iter().collect();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

fn walk(dir: &Path, depth: u8, out: &mut BTreeSet<String>) {
    each_font_file(dir, depth, &mut |path| {
        if let Ok(mut f) = File::open(path) {
            for name in file_families(&mut f).unwrap_or_default() {
                if !name.starts_with('.') && !name.trim().is_empty() {
                    out.insert(name);
                }
            }
        }
    });
}

/// Cada arquivo de fonte da pasta (e subpastas, até 4 níveis), em ordem de
/// nome (o resultado não depende da ordem do sistema de arquivos).
fn each_font_file(dir: &Path, depth: u8, f: &mut dyn FnMut(&Path)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            if depth < 4 {
                each_font_file(&path, depth + 1, f);
            }
            continue;
        }
        let ext = path
            .extension()
            .map(|x| x.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        // Só arquivo comum (o link é seguido): um FIFO com nome de fonte
        // travaria a leitura.
        if !matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "otc")
            || !std::fs::metadata(&path).is_ok_and(|m| m.is_file())
        {
            continue;
        }
        f(&path);
    }
}

/// Uma fonte instalada: arquivo, posição na coleção, nomes de família
/// (comum e tipográfica, em todos os idiomas), peso e itálico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceInfo {
    pub path: PathBuf,
    pub index: u32,
    pub names: Vec<String>,
    /// `usWeightClass` (400 normal, 700 negrito).
    pub weight: u16,
    pub italic: bool,
}

/// Todas as fontes das pastas, para achar a do documento por nome (spec 50
/// R18). Lê só o diretório e as tabelas `name` e `OS/2`.
pub fn faces(dirs: &[PathBuf]) -> Vec<FaceInfo> {
    let mut out = Vec::new();
    for d in dirs {
        each_font_file(d, 0, &mut |path| {
            if let Ok(mut f) = File::open(path) {
                for (index, names, weight, italic) in file_faces(&mut f).unwrap_or_default() {
                    out.push(FaceInfo {
                        path: path.to_path_buf(),
                        index,
                        names,
                        weight,
                        italic,
                    });
                }
            }
        });
    }
    out
}

type RawFace = (u32, Vec<String>, u16, bool);

/// Fontes de um arquivo: posição, nomes, peso e itálico.
pub fn file_faces<R: Read + Seek>(r: &mut R) -> Option<Vec<RawFace>> {
    let mut out = Vec::new();
    for (i, at) in offsets(r)?.into_iter().enumerate() {
        let Some((name, os2)) = tables(r, at) else {
            continue;
        };
        let names = all_families(&name);
        if names.is_empty() || names.iter().all(|n| n.starts_with('.')) {
            continue;
        }
        let os2 = os2.unwrap_or_default();
        let weight = u16_at(&os2, 4)
            .filter(|w| (1..=1000).contains(w))
            .unwrap_or(400);
        // fsSelection: itálico (bit 0) ou oblíquo (bit 9).
        let italic = u16_at(&os2, 62).is_some_and(|f| f & 0x201 != 0);
        out.push((i as u32, names, weight, italic));
    }
    Some(out)
}

fn read_at<R: Read + Seek>(r: &mut R, at: u64, len: usize) -> Option<Vec<u8>> {
    // Tabelas maiores que isso não são `name` de verdade.
    if len > 4 << 20 {
        return None;
    }
    r.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = vec![0; len];
    r.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// Famílias de um arquivo de fonte (uma por fonte da coleção).
pub fn file_families<R: Read + Seek>(r: &mut R) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for at in offsets(r)? {
        if let Some(name) = tables(r, at).and_then(|(n, _)| family_from_name_table(&n)) {
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    Some(out)
}

/// Início de cada fonte do arquivo (a coleção tem até 64).
fn offsets<R: Read + Seek>(r: &mut R) -> Option<Vec<u64>> {
    let head = read_at(r, 0, 12)?;
    Some(if &head[0..4] == b"ttcf" {
        let n = u32_at(&head, 8)?.min(64) as usize;
        let list = read_at(r, 12, n * 4)?;
        (0..n)
            .filter_map(|i| u32_at(&list, i * 4).map(u64::from))
            .collect()
    } else {
        vec![0]
    })
}

/// Tabelas `name` e `OS/2` da fonte que começa em `at`.
fn tables<R: Read + Seek>(r: &mut R, at: u64) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let head = read_at(r, at, 12)?;
    let count = u16_at(&head, 4)?.min(256) as usize;
    let dir = read_at(r, at + 12, count * 16)?;
    let find = |tag: &[u8]| {
        (0..count).find_map(|i| {
            let rec = &dir[i * 16..i * 16 + 16];
            (&rec[0..4] == tag).then(|| (u32_at(rec, 8), u32_at(rec, 12)))
        })
    };
    let (off, len) = find(b"name")?;
    let name = read_at(r, u64::from(off?), len? as usize)?;
    let os2 = find(b"OS/2").and_then(|(o, l)| read_at(r, u64::from(o?), (l? as usize).min(128)));
    Some((name, os2))
}

/// Família na tabela `name`: a tipográfica (16) ou a comum (1), em inglês
/// do Windows de preferência, senão a primeira legível.
pub fn family_from_name_table(t: &[u8]) -> Option<String> {
    let mut best: Option<(u8, String)> = None;
    for (platform, lang, id, text) in family_records(t) {
        // Tipográfica antes da comum; inglês do Windows antes do resto.
        let rank = u8::from(id == 16) * 2 + u8::from(platform == 3 && lang == 0x409);
        if best.as_ref().is_none_or(|(r, _)| rank > *r) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, s)| s)
}

/// Todos os nomes de família (comum e tipográfica, todos os idiomas), sem
/// repetição; o comum em inglês primeiro.
fn all_families(t: &[u8]) -> Vec<String> {
    let mut recs = family_records(t);
    recs.sort_by_key(|&(p, lang, id, _)| (id != 1, !(p == 3 && lang == 0x409)));
    let mut out: Vec<String> = Vec::new();
    for (.., text) in recs {
        if !out.iter().any(|n| n.eq_ignore_ascii_case(&text)) {
            out.push(text);
        }
    }
    out
}

/// Registros de família (1 e 16) legíveis: plataforma, idioma, id e texto.
fn family_records(t: &[u8]) -> Vec<(u16, u16, u16, String)> {
    let mut out = Vec::new();
    let (Some(count), Some(strings)) = (u16_at(t, 2), u16_at(t, 4)) else {
        return out;
    };
    let strings = strings as usize;
    for i in 0..count as usize {
        let rec = 6 + i * 12;
        let (Some(platform), Some(encoding), Some(lang), Some(id), Some(len), Some(off)) = (
            u16_at(t, rec),
            u16_at(t, rec + 2),
            u16_at(t, rec + 4),
            u16_at(t, rec + 6),
            u16_at(t, rec + 8),
            u16_at(t, rec + 10),
        ) else {
            break;
        };
        if id != 16 && id != 1 {
            continue;
        }
        let Some(raw) = t.get(strings + off as usize..strings + off as usize + len as usize) else {
            continue;
        };
        let text = match (platform, encoding) {
            (3, 0 | 1 | 10) | (0, _) => {
                let units: Vec<u16> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                String::from_utf16(&units).ok()
            }
            (1, 0) => Some(raw.iter().map(|&b| b as char).collect()),
            _ => None,
        };
        if let Some(text) = text.filter(|s| !s.trim().is_empty()) {
            out.push((platform, lang, id, text.trim().to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Fonte mínima: diretório com só a tabela `name`.
    fn font(names: &[(u16, u16, u16, u16, &str)]) -> Vec<u8> {
        let mut strings = Vec::new();
        let mut recs = Vec::new();
        for &(platform, encoding, lang, id, text) in names {
            let bytes: Vec<u8> = if platform == 1 {
                text.bytes().collect()
            } else {
                text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect()
            };
            for v in [
                platform,
                encoding,
                lang,
                id,
                bytes.len() as u16,
                strings.len() as u16,
            ] {
                recs.extend(v.to_be_bytes());
            }
            strings.extend(bytes);
        }
        let mut name = Vec::new();
        name.extend(0u16.to_be_bytes());
        name.extend((names.len() as u16).to_be_bytes());
        name.extend((6 + recs.len() as u16).to_be_bytes());
        name.extend(recs);
        name.extend(strings);
        let mut f = Vec::new();
        f.extend(0x0001_0000u32.to_be_bytes());
        f.extend(1u16.to_be_bytes());
        f.extend([0; 6]);
        f.extend(b"name");
        f.extend(0u32.to_be_bytes());
        f.extend(28u32.to_be_bytes());
        f.extend((name.len() as u32).to_be_bytes());
        f.extend(name);
        f
    }

    #[test]
    fn reads_the_family_name() {
        let f = font(&[
            (1, 0, 0, 1, "Mac Name"),
            (3, 1, 0x416, 1, "Fonte"),
            (3, 1, 0x409, 1, "Font Sans"),
        ]);
        assert_eq!(
            file_families(&mut Cursor::new(f)),
            Some(vec!["Font Sans".to_string()])
        );
        let typo = font(&[
            (3, 1, 0x409, 1, "Font Sans Light"),
            (3, 1, 0x409, 16, "Font Sans"),
        ]);
        assert_eq!(
            file_families(&mut Cursor::new(typo)),
            Some(vec!["Font Sans".to_string()])
        );
        let mac = font(&[(1, 0, 0, 1, "Only Mac")]);
        assert_eq!(
            file_families(&mut Cursor::new(mac)),
            Some(vec!["Only Mac".to_string()])
        );
    }

    /// Conferência manual: `cargo test -p papeo-office fonts -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn lists_system_fonts() {
        let start = std::time::Instant::now();
        let v = families(&system_font_dirs());
        println!(
            "{} famílias em {:?}: {:?}",
            v.len(),
            start.elapsed(),
            &v[..v.len().min(15)]
        );
        assert!(!v.is_empty());
    }

    #[test]
    fn faces_have_names_weight_and_style() {
        let mut f = font(&[
            (3, 1, 0x409, 1, "Font Sans Light"),
            (3, 1, 0x409, 16, "Font Sans"),
            (3, 1, 0x416, 1, "Fonte Leve"),
        ]);
        // Sem OS/2: peso normal, sem itálico.
        let faces = file_faces(&mut Cursor::new(f.clone())).unwrap();
        assert_eq!(
            faces,
            vec![(
                0,
                vec![
                    "Font Sans Light".into(),
                    "Fonte Leve".into(),
                    "Font Sans".into()
                ],
                400,
                false
            )]
        );
        // Com OS/2 (peso 700, fsSelection itálico): segunda tabela no diretório.
        let mut os2 = vec![0u8; 78];
        os2[4..6].copy_from_slice(&700u16.to_be_bytes());
        os2[62..64].copy_from_slice(&1u16.to_be_bytes());
        f[4..6].copy_from_slice(&2u16.to_be_bytes());
        let at = f.len() as u32 + 16;
        let mut rec = Vec::new();
        rec.extend(b"OS/2");
        rec.extend(0u32.to_be_bytes());
        rec.extend(at.to_be_bytes());
        rec.extend(78u32.to_be_bytes());
        // A tabela `name` anda 16 bytes com o registro novo.
        let name_at = u32_at(&f, 20).unwrap() + 16;
        f[20..24].copy_from_slice(&name_at.to_be_bytes());
        f.splice(28..28, rec);
        f.extend(os2);
        let faces = file_faces(&mut Cursor::new(f)).unwrap();
        assert_eq!((faces[0].2, faces[0].3), (700, true));
    }

    #[test]
    fn collections_and_garbage() {
        let one = font(&[(3, 1, 0x409, 1, "Uma")]);
        // Coleção com a mesma fonte duas vezes no deslocamento 20.
        let mut ttc = Vec::new();
        ttc.extend(b"ttcf");
        ttc.extend(0x0001_0000u32.to_be_bytes());
        ttc.extend(2u32.to_be_bytes());
        ttc.extend(20u32.to_be_bytes());
        ttc.extend(20u32.to_be_bytes());
        // O diretório aponta para a tabela relativa ao arquivo: acerta o deslocamento.
        let mut f = one.clone();
        f[20..24].copy_from_slice(&(28u32 + 20).to_be_bytes());
        ttc.extend(f);
        assert_eq!(
            file_families(&mut Cursor::new(ttc)),
            Some(vec!["Uma".to_string()])
        );
        assert_eq!(file_families(&mut Cursor::new(b"lixo".to_vec())), None);
        assert_eq!(file_families(&mut Cursor::new(vec![0; 40])), Some(vec![]));
    }
}
