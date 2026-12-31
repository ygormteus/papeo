//! Backup automático (spec 76): quando gravar, com que nome e quais cópias
//! antigas saem. Quem agenda e mostra é o app.
use crate::{export_backup, read_backup, Config, Organizer};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Cópias mantidas deste computador.
pub const KEEP: usize = 8;
const EVERY_SECS: u64 = 7 * 24 * 3600;
const RETRY_SECS: u64 = 3600;
const PREFIX: &str = "papeo-backup-auto-";

/// Estado deste computador, fora de `services.json`: não vai no backup nem
/// na sincronização (R6).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoBackup {
    /// Pasta escolhida; `None`: desligado.
    pub dir: Option<PathBuf>,
    /// Este computador, no nome dos arquivos: numa pasta compartilhada, um
    /// não apaga as cópias do outro.
    pub tag: String,
    /// Última cópia que deu certo e última tentativa (segundos Unix).
    pub last: u64,
    pub tried: u64,
    pub error: Option<String>,
}

fn valid_tag(tag: &str) -> bool {
    tag.len() == 8 && tag.bytes().all(|b| b.is_ascii_hexdigit())
}

impl AutoBackup {
    pub fn sanitized(mut self) -> Self {
        if !valid_tag(&self.tag) {
            self.tag = crate::service::random_hex()[..8].to_owned();
        }
        self.dir = self.dir.filter(|d| d.is_absolute());
        self
    }

    /// Está na hora de uma cópia? Datas no futuro: o relógio voltou.
    pub fn due(&self, now: u64) -> bool {
        let passed = |since: u64, wait: u64| since > now || now - since >= wait;
        self.dir.is_some()
            && passed(self.last, EVERY_SECS)
            && (self.error.is_none() || passed(self.tried, RETRY_SECS))
    }

    fn file(&self, date: &str) -> String {
        format!("{PREFIX}{}-{date}.json", self.tag)
    }

    /// `name` é uma cópia deste computador? Só nomes exatos: `date` no
    /// formato `AAAA-MM-DD`.
    fn owns(&self, name: &str) -> bool {
        name.strip_prefix(PREFIX)
            .and_then(|n| n.strip_prefix(self.tag.as_str()))
            .and_then(|n| n.strip_prefix('-'))
            .and_then(|n| n.strip_suffix(".json"))
            .is_some_and(|d| {
                d.len() == 10
                    && d.bytes().enumerate().all(|(i, b)| match i {
                        4 | 7 => b == b'-',
                        _ => b.is_ascii_digit(),
                    })
            })
    }

    /// Grava a cópia de hoje, confere que ela abre e só então tira as mais
    /// velhas (R2, R7). Não cria a pasta (R3): um disco desligado viraria uma
    /// pasta comum no lugar dele.
    pub fn write(
        &self,
        dir: &Path,
        date: &str,
        now_ms: u64,
        config: &Config,
        organizer: &Organizer,
    ) -> Result<PathBuf, String> {
        if !valid_tag(&self.tag) || !dir.is_dir() {
            return Err(crate::i18n::tr("A pasta do backup não foi encontrada.").into());
        }
        let path = dir.join(self.file(date));
        // Fora do rodízio até ser conferida: uma cópia ruim não troca a boa
        // do mesmo dia nem empurra as outras.
        let fresh = dir.join(format!("{PREFIX}{}.parcial", self.tag));
        let checked = export_backup(&fresh, config, organizer)
            .and_then(|()| read_backup(&fresh, now_ms).map(|_| ()))
            .and_then(|()| std::fs::rename(&fresh, &path).map_err(|e| e.to_string()));
        if let Err(e) = checked {
            let _ = std::fs::remove_file(&fresh);
            return Err(e);
        }
        self.prune(dir, &path);
        Ok(path)
    }

    /// `fresh`, a recém-gravada, fica mesmo com o relógio atrasado.
    fn prune(&self, dir: &Path, fresh: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut mine: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter(|e| e.file_name().to_str().is_some_and(|n| self.owns(n)))
            .map(|e| e.path())
            .filter(|p| p != fresh)
            .collect();
        // A data no nome já põe em ordem.
        mine.sort();
        let extra = mine.len().saturating_sub(KEEP - 1);
        for old in &mine[..extra] {
            let _ = std::fs::remove_file(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(dir: Option<&Path>) -> AutoBackup {
        AutoBackup {
            dir: dir.map(Path::to_path_buf),
            tag: "0a1b2c3d".into(),
            ..Default::default()
        }
    }

    #[test]
    fn runs_once_a_week_and_retries_every_hour() {
        let now = 1_800_000_000;
        assert!(!state(None).due(now));
        let mut s = state(Some(Path::new("/x")));
        assert!(s.due(now));
        s.last = now;
        s.tried = now;
        assert!(!s.due(now + EVERY_SECS - 1));
        assert!(s.due(now + EVERY_SECS));
        s.error = Some("disco".into());
        s.tried = now + EVERY_SECS;
        assert!(!s.due(now + EVERY_SECS + RETRY_SECS - 1));
        assert!(s.due(now + EVERY_SECS + RETRY_SECS));
        // Relógio que voltou não segura a cópia para sempre.
        s.error = None;
        s.last = now * 2;
        assert!(s.due(now));
    }

    #[test]
    fn keeps_the_newest_and_never_touches_other_files() {
        let dir = std::env::temp_dir().join(format!("papeo-auto-{}", crate::service::random_hex()));
        let s = state(Some(&dir));
        let config = crate::load(&dir.join("nada.json"));
        let org = Organizer::default();
        // Pasta que sumiu: erro, e ela não é criada.
        assert!(s.write(&dir, "2026-01-01", 1, &config, &org).is_err());
        assert!(!dir.exists());
        std::fs::create_dir_all(&dir).unwrap();
        let others = [
            "papeo-backup-auto-ffffffff-2020-01-01.json",
            "papeo-backup-2020-01-01.json",
            "papeo-backup-auto-0a1b2c3d-2020-01-01 (1).json",
            "papeo-backup-auto-0a1b2c3d-2020-01-01.json.bak",
        ];
        for name in others {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        for day in 1..=KEEP + 3 {
            let path = s
                .write(&dir, &format!("2026-01-{day:02}"), 1, &config, &org)
                .unwrap();
            assert_eq!(
                read_backup(&path, 1).unwrap().config.services.len(),
                config.services.len()
            );
        }
        let mut mine: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .filter(|n| s.owns(n))
            .collect();
        mine.sort();
        assert_eq!(mine.len(), KEEP);
        assert!(mine[0].ends_with("2026-01-04.json"), "{}", mine[0]);
        for name in others {
            assert!(dir.join(name).exists(), "{name}");
        }
        // Duas no mesmo dia: a segunda substitui.
        s.write(&dir, "2026-01-11", 1, &config, &org).unwrap();
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            KEEP + others.len()
        );
        // Relógio atrasado: a cópia de agora fica.
        let late = s.write(&dir, "2025-12-31", 1, &config, &org).unwrap();
        assert!(late.exists());
        // Uma cópia que não abre não troca a do dia nem fica na pasta.
        let good = std::fs::read(&late).unwrap();
        let mut bad = config.clone();
        let mut service: crate::Service = serde_json::from_value(serde_json::json!({
            "id": "a".repeat(16), "session": "b".repeat(16), "kind": "gmail",
            "name": "Teste", "color": "#000000", "url": "https://mail.google.com/"
        }))
        .unwrap();
        service.id = "../fora".into();
        bad.services.push(service);
        assert!(s.write(&dir, "2025-12-31", 1, &bad, &org).is_err());
        assert_eq!(std::fs::read(&late).unwrap(), good);
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            KEEP + others.len()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_broken_file_is_repaired() {
        let s = AutoBackup {
            dir: Some("relativa".into()),
            tag: "../fora".into(),
            ..Default::default()
        }
        .sanitized();
        assert!(valid_tag(&s.tag) && s.dir.is_none());
        assert_eq!(s.clone().sanitized(), s);
    }
}
