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
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            if depth < 4 {
                walk(&path, depth + 1, out);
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
        if let Ok(mut f) = File::open(&path) {
            for name in file_families(&mut f).unwrap_or_default() {
                if !name.starts_with('.') && !name.trim().is_empty() {
                    out.insert(name);
                }
            }
        }
    }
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
    let head = read_at(r, 0, 12)?;
    let offsets: Vec<u64> = if &head[0..4] == b"ttcf" {
        let n = u32_at(&head, 8)?.min(64) as usize;
        let list = read_at(r, 12, n * 4)?;
        (0..n)
            .filter_map(|i| u32_at(&list, i * 4).map(u64::from))
            .collect()
    } else {
        vec![0]
    };
    let mut out = Vec::new();
    for at in offsets {
        if let Some(name) = font_family(r, at) {
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    Some(out)
}

fn font_family<R: Read + Seek>(r: &mut R, at: u64) -> Option<String> {
    let head = read_at(r, at, 12)?;
    let tables = u16_at(&head, 4)?.min(256) as usize;
    let dir = read_at(r, at + 12, tables * 16)?;
    let (off, len) = (0..tables).find_map(|i| {
        let rec = &dir[i * 16..i * 16 + 16];
        (&rec[0..4] == b"name").then(|| (u32_at(rec, 8), u32_at(rec, 12)))
    })?;
    let table = read_at(r, u64::from(off?), len? as usize)?;
    family_from_name_table(&table)
}

/// Família na tabela `name`: a tipográfica (16) ou a comum (1), em inglês
/// do Windows de preferência, senão a primeira legível.
pub fn family_from_name_table(t: &[u8]) -> Option<String> {
    let count = u16_at(t, 2)? as usize;
    let strings = u16_at(t, 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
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
        let Some(text) = text.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        // Tipográfica antes da comum; inglês do Windows antes do resto.
        let rank = u8::from(id == 16) * 2 + u8::from(platform == 3 && lang == 0x409);
        if best.as_ref().is_none_or(|(r, _)| rank > *r) {
            best = Some((rank, text.trim().to_string()));
        }
    }
    best.map(|(_, s)| s)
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
