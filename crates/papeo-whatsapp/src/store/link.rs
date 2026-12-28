//! Estado do vínculo fora do histórico e do SQLite. Antes de uma sessão
//! receber eventos, fica uma marca de execução no diretório de configuração.
//! Só uma saída normal a retira. Depois de uma interrupção, o histórico
//! permanece fechado até a pessoa pedir e o WhatsApp confirmar o vínculo.
use super::Store;
use std::{
    fs,
    io::{self, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const LINKED: &str = "linked";

#[derive(Clone)]
pub struct Binding {
    dir: PathBuf,
    pending: PathBuf,
    blocked: PathBuf,
    // Um byte já reservado fora da pasta do histórico. O descritor fica
    // aberto para revogar mesmo sem poder criar arquivos ou reabrir a pasta.
    reservation: Arc<Mutex<Option<fs::File>>>,
}

pub enum Resume {
    Fresh,
    /// Houve revogação, mas a exclusão ainda precisa ser concluída.
    CleanupRequired,
    Interrupted,
    Ready(Box<Store>),
}

fn mark(path: &Path) -> io::Result<()> {
    fs::File::create(path)?.sync_all()
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

impl Binding {
    /// O identificador de sessão é gerado pelo Papeo. Cada conta tem seus
    /// próprios arquivos de controle, sem dados de contato ou mensagem.
    pub fn new(dir: PathBuf, control: PathBuf) -> Self {
        Self {
            dir,
            pending: control.with_extension("pending"),
            blocked: control.with_extension("revoked"),
            reservation: Arc::default(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn revoked(&self) -> io::Result<bool> {
        if self.blocked.try_exists()? || self.dir.with_extension("unlinked").try_exists()? {
            return Ok(true);
        }
        match fs::read(&self.pending) {
            Ok(marker) if marker == b"0" => Ok(true),
            Ok(marker) if marker == b"1" => Ok(false),
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Uma pasta com histórico, mas sem marca positiva nem revogação
    /// conhecida, nunca é tratada como a sobra descartável de um QR.
    pub fn linked(&self) -> io::Result<bool> {
        if self.revoked()? {
            return Ok(false);
        }
        match fs::read(self.dir.join(LINKED)) {
            Ok(marker) if marker == b"1" => Ok(true),
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.ensure_no_history()?;
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    fn ensure_no_history(&self) -> io::Result<()> {
        // Só arquivos da negociação não concluída podem ser descartados.
        let entries = match fs::read_dir(&self.dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_file()
                || !matches!(
                    entry.file_name().to_str(),
                    Some("wa.db" | "wa.db-wal" | "wa.db-shm" | "wa.db-journal" | "linked.tmp")
                )
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(())
    }

    /// Antes de entregar até mesmo a cópia offline. Uma queda a partir
    /// daqui exige nova confirmação da conta, sem abrir o índice antigo.
    pub fn open(&self) -> io::Result<Resume> {
        if !self.linked()? {
            return Ok(if self.revoked()? {
                Resume::CleanupRequired
            } else {
                Resume::Fresh
            });
        }
        if self.pending.try_exists()? {
            // Também a recuperação tem de conseguir desativar o vínculo.
            let file = fs::OpenOptions::new().write(true).open(&self.pending)?;
            *self.reservation.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
            return Ok(Resume::Interrupted);
        }
        let store = Store::try_open(&self.dir)?;
        self.reserve()?;
        Ok(Resume::Ready(Box::new(store)))
    }

    fn reserve(&self) -> io::Result<()> {
        if self.revoked()? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        fs::create_dir_all(self.pending.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.pending)?;
        file.write_all(b"1")?;
        file.sync_all()?;
        *self.reservation.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
        Ok(())
    }

    /// Depois da limpeza da sessão anterior e antes de pedir um QR novo.
    pub fn begin_pairing(&self) -> io::Result<()> {
        if self.linked()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.reserve()
    }

    /// Só vale para um aparelho que já tinha vínculo. Não use em resposta
    /// a um novo QR. A leitura do histórico aguarda o evento Connected.
    pub fn verified_store(&self) -> io::Result<Store> {
        if !self.pending.is_file() || !self.linked()? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Store::try_open(&self.dir)
    }

    /// Chamada sob a mesma trava que retira uma geração. Sem marca durável,
    /// a aplicação não entra em Connecting nem aceita dados do novo login.
    pub fn confirm(&self) -> io::Result<()> {
        if !self.pending.is_file() || self.revoked()? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if self.linked()? {
            return Ok(());
        }
        let file = self.dir.join(LINKED);
        super::write_atomic(&file, b"1")?;
        fs::OpenOptions::new().write(true).open(file)?.sync_all()
    }

    /// Somente ao encerrar um vínculo confirmado, depois de parar a geração.
    pub fn finish(&self) -> io::Result<()> {
        if self.linked()? {
            self.release();
            remove(&self.pending)?;
        }
        Ok(())
    }

    fn release(&self) {
        self.reservation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
    }

    fn deny_reserved(&self) -> io::Result<()> {
        let mut slot = self.reservation.lock().unwrap_or_else(|e| e.into_inner());
        let file = slot.as_mut().ok_or(io::ErrorKind::NotFound)?;
        file.rewind()?;
        file.write_all(b"0")?;
        file.sync_all()
    }

    /// O byte reservado não depende de criar um arquivo nem de remover
    /// a marca positiva. Falha em todos os meios exige avisar e repetir.
    pub fn revoke(&self) -> io::Result<()> {
        let reserved = self.deny_reserved();
        let independent = mark(&self.blocked);
        let local = mark(&self.dir.with_extension("unlinked"));
        let removed = remove(&self.dir.join(LINKED));
        reserved.or(independent).or(local).or(removed)
    }

    /// Exclusivo de Desvincular confirmado ou logout do celular. Se só a
    /// remoção de linked funcionou, a pasta sem marca ainda pode ser limpa
    /// por essa decisão explícita. Um novo QR não recebe essa autorização.
    pub fn erase_after_logout(&self, central_cleared: bool) -> io::Result<()> {
        self.revoke()?;
        if !central_cleared && !self.revoked()? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.clear_files(central_cleared)
    }

    pub fn clear_unlinked(&self, central_cleared: bool) -> io::Result<()> {
        if self.linked()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.clear_files(central_cleared)
    }

    fn clear_files(&self, central_cleared: bool) -> io::Result<()> {
        match fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            result => result?,
        }
        if central_cleared {
            self.release();
            remove(&self.pending)?;
            remove(&self.dir.with_extension("unlinked"))?;
            remove(&self.blocked)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::tmp;

    fn linked() -> (PathBuf, Binding) {
        let root = tmp();
        let link = Binding::new(
            root.join("session/papeo-whatsapp"),
            root.join("config/wa/s123"),
        );
        fs::create_dir_all(link.dir()).unwrap();
        link.begin_pairing().unwrap();
        link.confirm().unwrap();
        fs::write(
            link.dir.join("chats.json"),
            br#"{"chats":[{"id":"123@lid","ts":1}]}"#,
        )
        .unwrap();
        fs::write(link.dir.join("wa.db"), b"example").unwrap();
        (root, link)
    }

    #[test]
    fn restart_during_logout_never_reopens_old_history_or_keys() {
        let (root, link) = linked();
        assert!(link.clear_unlinked(true).is_err());
        link.revoke().unwrap();
        // Até uma cópia remanescente da marca antiga perde para a revogação.
        fs::write(link.dir.join(LINKED), b"1").unwrap();
        assert!(matches!(link.open().unwrap(), Resume::CleanupRequired));
        assert!(link.verified_store().is_err());
        assert!(link.confirm().is_err());
        link.clear_unlinked(false).unwrap();
        assert!(!link.dir.exists());
        assert!(link.revoked().unwrap());
        assert!(link.begin_pairing().is_err());
        link.clear_unlinked(true).unwrap();
        assert!(!link.revoked().unwrap());
        fs::create_dir(&link.dir).unwrap();
        link.begin_pairing().unwrap();
        link.confirm().unwrap();
        assert!(!link.verified_store().unwrap().has_chat("123@lid"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn interrupted_cleanup_is_not_a_fresh_account_on_restart() {
        let (root, link) = linked();
        link.revoke().unwrap();
        drop(link);
        let restart = || {
            Binding::new(
                root.join("session/papeo-whatsapp"),
                root.join("config/wa/s123"),
            )
        };
        let retry = restart();
        assert!(matches!(retry.open().unwrap(), Resume::CleanupRequired));
        assert!(retry.verified_store().is_err());
        assert!(retry.begin_pairing().is_err());
        retry.erase_after_logout(false).unwrap();
        drop(retry);
        let again = restart();
        assert!(matches!(again.open().unwrap(), Resume::CleanupRequired));
        again.erase_after_logout(true).unwrap();
        assert!(matches!(restart().open().unwrap(), Resume::Fresh));
        fs::remove_dir_all(root).unwrap();
    }

    // No Windows, um arquivo no lugar da pasta pai pode fazer remove_file
    // retornar NotFound, que conta como remoção concluída. Diretórios nos
    // destinos impedem tanto a criação quanto a remoção como arquivo.
    fn block_session_files(root: &Path, link: &mut Binding) {
        link.dir = root.join("busy");
        fs::create_dir_all(link.dir.join(LINKED)).unwrap();
        fs::create_dir(link.dir.with_extension("unlinked")).unwrap();
    }

    fn block_all_marker_files(root: &Path, link: &mut Binding) {
        block_session_files(root, link);
        link.blocked = root.join("blocked");
        fs::create_dir(&link.blocked).unwrap();
    }

    #[test]
    fn independent_revocation_wins_even_if_the_session_files_cannot_change() {
        let (root, mut link) = linked();
        let original = link.dir.clone();
        link.release();
        block_session_files(&root, &mut link);
        link.revoke().unwrap();
        assert!(link.blocked.is_file());
        assert_eq!(fs::read(&link.pending).unwrap(), b"1");
        link.dir = original;
        assert!(link.dir.join(LINKED).is_file());
        assert!(!link.dir.with_extension("unlinked").exists());
        assert!(matches!(link.open().unwrap(), Resume::CleanupRequired));
        assert!(link.verified_store().is_err());
        link.clear_unlinked(true).unwrap();
        assert!(!link.dir.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reserved_byte_blocks_recovery_when_all_marker_paths_are_unwritable() {
        for interrupted in [false, true] {
            let (root, mut link) = linked();
            if interrupted {
                link = Binding::new(link.dir.clone(), root.join("config/wa/s123"));
                assert!(matches!(link.open().unwrap(), Resume::Interrupted));
            }
            let original = link.dir.clone();
            block_all_marker_files(&root, &mut link);
            link.revoke().unwrap();
            assert_eq!(fs::read(&link.pending).unwrap(), b"0");
            drop(link);
            assert_eq!(fs::read(original.join(LINKED)).unwrap(), b"1");
            let link = Binding::new(original, root.join("config/wa/s123"));
            assert!(link.revoked().unwrap());
            assert!(matches!(link.open().unwrap(), Resume::CleanupRequired));
            assert!(link.verified_store().is_err());
            assert!(link.begin_pairing().is_err());
            assert!(link.confirm().is_err());
            link.erase_after_logout(true).unwrap();
            assert!(!link.revoked().unwrap());
            assert!(!link.dir.exists());
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn missing_positive_marker_allows_only_an_explicit_cleanup() {
        let (root, link) = linked();
        fs::remove_file(link.dir.join(LINKED)).unwrap();
        drop(link);
        let link = Binding::new(
            root.join("session/papeo-whatsapp"),
            root.join("config/wa/s123"),
        );
        assert!(link.open().is_err());
        assert!(link.verified_store().is_err());
        assert!(link.clear_unlinked(true).is_err());
        assert!(link.begin_pairing().is_err());
        assert!(link.dir.join("chats.json").is_file());
        link.erase_after_logout(true).unwrap();
        assert!(!link.dir.exists());
        assert!(!link.pending.exists());
        assert!(matches!(link.open().unwrap(), Resume::Fresh));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refusal_of_every_write_and_removal_is_an_error() {
        let (root, mut link) = linked();
        link.release();
        block_all_marker_files(&root, &mut link);
        assert!(link.revoke().is_err());
        assert!(link.erase_after_logout(true).is_err());
        assert!(link.dir.join(LINKED).is_dir());
        assert_eq!(fs::read(&link.pending).unwrap(), b"1");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn interrupted_session_needs_validation_before_history_but_clean_exit_allows_offline() {
        let (root, link) = linked();
        // A reserva já existia antes de qualquer evento. Se não for possível
        // gravar nada na saída, a marca positiva sozinha nunca dá acesso.
        assert!(matches!(link.open().unwrap(), Resume::Interrupted));
        assert!(link.verified_store().unwrap().has_chat("123@lid"));
        link.finish().unwrap();
        let Resume::Ready(store) = link.open().unwrap() else {
            panic!()
        };
        assert!(store.has_chat("123@lid"));
        assert!(link.pending.is_file());
        assert!(matches!(link.open().unwrap(), Resume::Interrupted));
        link.revoke().unwrap();
        link.finish().unwrap();
        assert!(link.pending.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_reservation_or_confirmation_never_grants_access() {
        let root = tmp();
        let blocked = root.join("blocked");
        fs::write(&blocked, b"busy").unwrap();
        let mut link = Binding::new(root.join("session"), blocked.join("wa/s123"));
        fs::create_dir(&link.dir).unwrap();
        assert!(link.begin_pairing().is_err());
        assert!(link.confirm().is_err());
        assert!(!link.dir.join(LINKED).exists());
        link = Binding::new(link.dir, root.join("config/s123"));
        link.begin_pairing().unwrap();
        fs::create_dir(link.dir.join("linked.tmp")).unwrap();
        assert!(link.confirm().is_err());
        assert!(!link.dir.join(LINKED).exists());
        assert!(link.verified_store().is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_marker_never_discards_history_and_failed_cleanup_blocks_reuse() {
        let (root, link) = linked();
        fs::remove_file(link.dir.join(LINKED)).unwrap();
        assert!(link.open().is_err());
        assert!(link.clear_unlinked(true).is_err());
        assert!(link.begin_pairing().is_err());
        assert!(link.confirm().is_err());
        assert!(link.dir.join("wa.db").exists());
        fs::write(link.dir.join(LINKED), b"bad").unwrap();
        assert!(link.open().is_err());
        assert!(link.clear_unlinked(true).is_err());
        assert!(link.dir.join("chats.json").exists());
        link.revoke().unwrap();
        fs::remove_dir_all(&link.dir).unwrap();
        fs::write(&link.dir, b"bloqueado").unwrap();
        assert!(link.clear_unlinked(true).is_err());
        assert!(link.revoked().unwrap());
        assert!(matches!(link.open().unwrap(), Resume::CleanupRequired));
        fs::remove_dir_all(root).unwrap();
    }
}
