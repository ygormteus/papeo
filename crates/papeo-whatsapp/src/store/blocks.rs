//! Listas pequenas continuam em JSON. Em listas longas o JSON vira um
//! manifesto: primeiro gravamos blocos imutáveis próprios desta conversa,
//! depois publicamos o manifesto e só então removemos blocos substituídos.
//! Uma queda antes da troca deixa a versão anterior inteira e legível.
use super::{write_atomic, Msg, MSGS_KEEP_MORE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs, io, path::Path};

const BLOCK: usize = 128;
const VERSION: u8 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    blocks: Vec<String>,
}

fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn read(path: &Path) -> io::Result<Vec<Msg>> {
    match fs::read(path) {
        Ok(bytes) => decode(path, &bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // Blocos sem manifesto não são uma conversa vazia. Mantenha o
            // histórico intacto até que a leitura possa ser retomada.
            if path.with_extension("parts").try_exists()? {
                Err(invalid())
            } else {
                Ok(Vec::new())
            }
        }
        Err(e) => Err(e),
    }
}

pub(super) fn read_existing(path: &Path) -> io::Result<Vec<Msg>> {
    decode(path, &fs::read(path)?)
}

fn decode(path: &Path, bytes: &[u8]) -> io::Result<Vec<Msg>> {
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') {
        return serde_json::from_slice(bytes).map_err(io::Error::other);
    }
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(io::Error::other)?;
    if manifest.version != VERSION
        || manifest.blocks.is_empty()
        || manifest.blocks.len() > MSGS_KEEP_MORE
    {
        return Err(invalid());
    }
    let dir = path.with_extension("parts");
    let mut out = Vec::new();
    for key in manifest.blocks {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let block = fs::read(dir.join(&key))?;
        if digest(&block) != key {
            return Err(invalid());
        }
        let mut list: Vec<Msg> = serde_json::from_slice(&block).map_err(io::Error::other)?;
        if list.is_empty() || list.len() > BLOCK || out.len() + list.len() > MSGS_KEEP_MORE {
            return Err(invalid());
        }
        out.append(&mut list);
    }
    Ok(out)
}

// Um ponto de corte depende do ID, não da posição. Mesmo ao sair a
// mensagem mais antiga pelo teto, os blocos no meio podem ser reutilizados.
fn boundary(id: &str) -> bool {
    id.bytes()
        .fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32))
        % 64
        == 0
}

pub(super) fn write(path: &Path, list: &[Msg]) -> io::Result<()> {
    write_prepared(path, list, |_| Ok(()))
}

/// No caso de uma união, o índice precisa reconhecer a versão que vai
/// entrar no lugar da anterior. Os blocos novos ainda são imutáveis.
pub(super) fn write_prepared(
    path: &Path,
    list: &[Msg],
    prepare: impl FnOnce(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let dir = path.with_extension("parts");
    if list.len() <= BLOCK {
        let data = serde_json::to_vec(list).map_err(io::Error::other)?;
        prepare(&data)?;
        write_atomic(path, &data)?;
        if dir.exists() {
            let _ = fs::remove_dir_all(dir);
        }
        return Ok(());
    }
    // Uma queda enquanto se escreve o primeiro conjunto de blocos
    // precisa deixar uma versão anterior legível. Não invente uma
    // versão se já havia blocos sem manifesto.
    if !path.try_exists()? && !dir.try_exists()? {
        write_atomic(path, b"[]")?;
    }
    fs::create_dir_all(&dir)?;
    let mut parts = Manifest {
        version: VERSION,
        blocks: Vec::new(),
    };
    let mut remaining = list;
    while !remaining.is_empty() {
        let n = remaining
            .iter()
            .take(BLOCK)
            .position(|m| boundary(&m.id))
            .map_or(remaining.len().min(BLOCK), |i| i + 1);
        let (part, rest) = remaining.split_at(n);
        remaining = rest;
        let bytes = serde_json::to_vec(part).map_err(io::Error::other)?;
        let key = digest(&bytes);
        let file = dir.join(&key);
        // O mesmo tamanho não garante que o conteúdo ainda seja o do bloco.
        // Se ele ficou ilegível, um erro de permissão não é sinal de ausência.
        match fs::read(&file) {
            Ok(old) if old == bytes => {}
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => write_atomic(&file, &bytes)?,
        }
        parts.blocks.push(key);
    }
    let manifest = serde_json::to_vec(&parts).map_err(io::Error::other)?;
    prepare(&manifest)?;
    write_atomic(path, &manifest)?;
    let live: HashSet<_> = parts.blocks.into_iter().collect();
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            if let Some(key) = e.file_name().to_str() {
                if !live.contains(key) && key.trim_end_matches(".tmp").len() == 64 {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
    }
    Ok(())
}

pub(super) fn remove(path: &Path) -> io::Result<()> {
    fn missing_ok(result: io::Result<()>) -> io::Result<()> {
        match result {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
    let manifest = missing_ok(fs::remove_file(path));
    let blocks = missing_ok(fs::remove_dir_all(path.with_extension("parts")));
    manifest.and(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incremental_replacement_and_recovery() {
        let dir = super::super::tests::tmp();
        let path = dir.join("chat.json");
        let mut list: Vec<Msg> = (0..500)
            .map(|i| Msg {
                id: format!("id{i}"),
                text: "abc".repeat(75),
                ..Default::default()
            })
            .collect();
        let legacy = serde_json::to_vec(&list).unwrap();
        fs::write(&path, &legacy).unwrap();
        assert_eq!(read(&path).unwrap(), list);
        write(&path, &list).unwrap();
        let before: Manifest = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let previous = list.clone();
        list.remove(0);
        list.push(Msg {
            id: "nova".into(),
            ..Default::default()
        });
        let fail = path.with_extension("tmp");
        fs::create_dir(&fail).unwrap();
        assert!(write(&path, &list).is_err());
        assert_eq!(read(&path).unwrap(), previous);
        fs::remove_dir(fail).unwrap();
        write(&path, &list).unwrap();
        assert_eq!(read(&path).unwrap(), list);
        let after: Manifest = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let bytes: u64 = after
            .blocks
            .iter()
            .filter(|k| !before.blocks.contains(k))
            .map(|k| {
                fs::metadata(path.with_extension("parts").join(k))
                    .unwrap()
                    .len()
            })
            .sum();
        let written = bytes + fs::metadata(&path).unwrap().len();
        println!(
            "histórico 500: {} bytes completos, {written} bytes alterados",
            legacy.len()
        );
        assert!(written < legacy.len() as u64 / 2);
        let file = path.with_extension("parts").join(&after.blocks[0]);
        let length = fs::metadata(&file).unwrap().len() as usize;
        fs::write(&file, vec![b' '; length]).unwrap();
        assert!(read(&path).is_err());
        write(&path, &list).unwrap();
        assert_eq!(read(&path).unwrap(), list);
        fs::write(&file, b"[]").unwrap();
        assert!(read(&path).is_err());
        write(&path, &list[..2]).unwrap();
        assert!(!path.with_extension("parts").exists());
        assert_eq!(read(&path).unwrap(), list[..2]);
        fs::remove_dir_all(dir).unwrap();
    }
}
