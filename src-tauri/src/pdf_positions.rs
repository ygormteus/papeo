//! Posição de leitura por arquivo do leitor de PDF (spec 36 R9): página e
//! zoom de cada PDF do disco, em `pdf-positions.json` na pasta de
//! configuração. Só neste computador: fora da sincronização e dos backups;
//! "Esqueci o PIN" apaga. No máximo [`MAX`] arquivos (os mais antigos saem).
//! O mapa tem lock próprio, nunca segurado junto do `AppState::lock()`.

use crate::state::{now_secs, AppState};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Manager};

const FILE: &str = "pdf-positions.json";
/// Arquivos lembrados.
pub const MAX: usize = 200;
/// Zoom aceito (o mesmo da interface).
pub const MIN_ZOOM: f64 = 0.25;
pub const MAX_ZOOM: f64 = 8.0;

/// Onde a pessoa parou: página (base 0) e zoom.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub page: usize,
    pub zoom: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Saved {
    page: usize,
    zoom: f64,
    /// Último uso, em segundos Unix.
    at: u64,
}

type Map = HashMap<String, Saved>;

/// `None`: ainda não lido do disco.
static MAP: Mutex<Option<Map>> = Mutex::new(None);

fn file(app: &AppHandle) -> PathBuf {
    app.state::<AppState>()
        .store_path
        .parent()
        .map(|d| d.join(FILE))
        .unwrap_or_else(|| PathBuf::from(FILE))
}

/// Chave do arquivo: o caminho; no Windows sem diferença de caixa.
fn key(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

fn valid_zoom(zoom: f64) -> bool {
    zoom.is_finite() && (MIN_ZOOM..=MAX_ZOOM).contains(&zoom)
}

/// Conteúdo do arquivo; ilegível ou com entradas ruins: o que der para
/// aproveitar (nada, no pior caso).
fn parse(bytes: &[u8]) -> Map {
    let mut map: Map = serde_json::from_slice(bytes).unwrap_or_default();
    map.retain(|_, s| valid_zoom(s.zoom));
    prune(&mut map, MAX);
    map
}

/// Tira os mais antigos até sobrarem `max` (empate: a menor chave sai).
fn prune(map: &mut Map, max: usize) {
    if map.len() <= max {
        return;
    }
    let mut order: Vec<(u64, String)> = map.iter().map(|(k, s)| (s.at, k.clone())).collect();
    order.sort();
    let extra = map.len() - max;
    for (_, k) in order.into_iter().take(extra) {
        map.remove(&k);
    }
}

fn map(app: &AppHandle) -> MutexGuard<'static, Option<Map>> {
    let mut guard = MAP.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(
            std::fs::read(file(app))
                .map(|b| parse(&b))
                .unwrap_or_default(),
        );
    }
    guard
}

/// Posição guardada do arquivo, se houver.
pub fn get(app: &AppHandle, path: &Path) -> Option<Position> {
    map(app)
        .as_ref()
        .and_then(|m| m.get(&key(path)))
        .map(|s| Position {
            page: s.page,
            zoom: s.zoom,
        })
}

/// Guarda a posição (zoom fora da faixa é recusado) e grava o arquivo sob o
/// lock do mapa (gravações em ordem).
pub fn set(app: &AppHandle, path: &Path, position: Position) -> Result<(), String> {
    if !valid_zoom(position.zoom) {
        return Err("badZoom".into());
    }
    let mut guard = map(app);
    let m = guard.get_or_insert_with(Map::new);
    m.insert(
        key(path),
        Saved {
            page: position.page,
            zoom: position.zoom,
            at: now_secs(),
        },
    );
    prune(m, MAX);
    let body = serde_json::to_vec(m).map_err(|e| e.to_string())?;
    papeo_core::write_atomic(&file(app), &body)
}

/// "Esqueci o PIN": o mapa e o arquivo somem.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let mut guard = MAP.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(Map::new());
    match std::fs::remove_file(file(app)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(page: usize, zoom: f64, at: u64) -> Saved {
        Saved { page, zoom, at }
    }

    #[test]
    fn unreadable_or_bad_entries_become_empty() {
        assert!(parse(b"").is_empty());
        assert!(parse(b"[1,2]").is_empty());
        assert!(parse(b"{\"a\":{\"page\":1}}").is_empty());
        let m = parse(
            br#"{"a":{"page":2,"zoom":1.5,"at":9},"b":{"page":1,"zoom":99,"at":9},"c":{"page":1,"zoom":0.1,"at":9}}"#,
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m["a"], saved(2, 1.5, 9));
    }

    #[test]
    fn prune_drops_the_oldest() {
        let mut m: Map = (0..5)
            .map(|i| (format!("f{i}"), saved(i, 1.0, 100 - i as u64)))
            .collect();
        prune(&mut m, 3);
        let mut keys: Vec<_> = m.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["f0", "f1", "f2"]);
        prune(&mut m, 3);
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn file_over_the_limit_is_pruned_on_read() {
        let m: Map = (0..MAX + 7)
            .map(|i| (format!("f{i}"), saved(0, 1.0, i as u64)))
            .collect();
        let read = parse(&serde_json::to_vec(&m).unwrap());
        assert_eq!(read.len(), MAX);
        assert!(!read.contains_key("f0") && read.contains_key(&format!("f{}", MAX + 6)));
    }

    #[test]
    fn zoom_limits() {
        for z in [MIN_ZOOM, 1.0, MAX_ZOOM] {
            assert!(valid_zoom(z));
        }
        for z in [0.0, 0.2, 8.5, f64::NAN, f64::INFINITY, -1.0] {
            assert!(!valid_zoom(z));
        }
    }

    #[test]
    fn keys_ignore_case_only_on_windows() {
        let a = key(Path::new("C:/Docs/A.pdf"));
        let b = key(Path::new("c:/docs/a.pdf"));
        assert_eq!(a == b, cfg!(windows));
    }
}
