//! Mídia baixada guardada em disco (spec 52, R39): a foto que já apareceu
//! não baixa de novo. Um arquivo por mensagem em `media/` da pasta da conta,
//! com nome pelo hash da conversa e do id; as menos usadas saem quando passa
//! do teto. Sai junto com a pasta (desvincular, remover a conta, "Esqueci o
//! PIN").

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const DIR: &str = "media";

fn path(dir: &Path, chat: &str, id: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(chat.as_bytes());
    h.update([0]);
    h.update(id.as_bytes());
    let name: String = h
        .finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    dir.join(DIR).join(name)
}

/// A mídia guardada, se houver (e marca como usada agora).
pub fn get(dir: &Path, chat: &str, id: &str) -> Option<Vec<u8>> {
    let p = path(dir, chat, id);
    let bytes = std::fs::read(&p).ok()?;
    if let Ok(f) = std::fs::File::options().write(true).open(&p) {
        let _ = f.set_modified(SystemTime::now());
    }
    Some(bytes)
}

/// Guarda a mídia (gravação atômica) e tira as menos usadas acima de `max`
/// bytes no total.
pub fn put(dir: &Path, chat: &str, id: &str, bytes: &[u8], max: u64) -> std::io::Result<()> {
    let p = path(dir, chat, id);
    let folder = dir.join(DIR);
    std::fs::create_dir_all(&folder)?;
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &p)?;
    trim(&folder, max);
    Ok(())
}

/// Tira a mídia guardada de uma mensagem (conversa ou mensagem apagada).
pub fn remove(dir: &Path, chat: &str, id: &str) {
    let _ = std::fs::remove_file(path(dir, chat, id));
}

/// Apaga as mais antigas (pela última vez usada) até ficar em 80% do teto.
fn trim(folder: &Path, max: u64) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            meta.is_file().then(|| {
                (
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    meta.len(),
                    e.path(),
                )
            })
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= max {
        return;
    }
    files.sort_by_key(|f| f.0);
    let target = max / 10 * 8;
    for (_, len, p) in files {
        if total <= target {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_and_trims_the_least_used() {
        let dir = std::env::temp_dir().join(format!(
            "papeo-wa-cache-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(get(&dir, "a@s.whatsapp.net", "1").is_none());
        put(&dir, "a@s.whatsapp.net", "1", &[1; 400], 1000).unwrap();
        assert_eq!(get(&dir, "a@s.whatsapp.net", "1").unwrap().len(), 400);
        assert!(
            get(&dir, "b@s.whatsapp.net", "1").is_none(),
            "outra conversa"
        );
        // A primeira fica mais velha que as próximas.
        let old = SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(path(&dir, "a@s.whatsapp.net", "1"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        put(&dir, "a@s.whatsapp.net", "2", &[2; 400], 1000).unwrap();
        put(&dir, "a@s.whatsapp.net", "3", &[3; 400], 1000).unwrap();
        assert!(
            get(&dir, "a@s.whatsapp.net", "1").is_none(),
            "a menos usada saiu"
        );
        assert!(get(&dir, "a@s.whatsapp.net", "3").is_some());
        remove(&dir, "a@s.whatsapp.net", "3");
        assert!(get(&dir, "a@s.whatsapp.net", "3").is_none(), "apagada");
        let _ = std::fs::remove_dir_all(dir);
    }
}
