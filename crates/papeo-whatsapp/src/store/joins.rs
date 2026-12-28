//! A mensagem e o índice são trocados em arquivos distintos. Antes de
//! publicar uma união, o diário registra como reconhecer as duas versões.
//! Assim uma interrupção preserva exatamente o destino que recebeu os dados,
//! inclusive quando o número do contato mudou durante a gravação.
use super::{
    blocks, file_key, is_lid, is_pn, write_atomic, Chat, Index, MergeReceipt, Store, INDEX_FILE,
    MSGS_DIR,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PendingJoin {
    before: Option<String>,
    after: String,
    row: Chat,
    routes: HashMap<String, String>,
}

// O cabeçalho é a própria lista pequena ou o manifesto dos blocos. A
// verificação do manifesto inclui a leitura dos blocos antes da recuperação.
fn fingerprint(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(blocks::digest(&bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

// Uma agenda com milhares de contatos não precisa ser gravada para
// cada conversa. Cada registro já serializado pode entrar na próxima troca
// do diário sem converter de novo a prévia e todas as rotas.
pub(super) type JoinLog = HashMap<String, Vec<u8>>;

pub(super) fn log_path(dir: &Path) -> std::path::PathBuf {
    dir.join("joins.json")
}

fn persist(log: &JoinLog, dir: &Path) -> io::Result<()> {
    let mut data = Vec::with_capacity(log.values().map(|entry| entry.len() + 1).sum::<usize>() + 2);
    data.push(b'[');
    for (n, entry) in log.values().enumerate() {
        if n > 0 {
            data.push(b',');
        }
        data.extend_from_slice(entry);
    }
    data.push(b']');
    write_atomic(&log_path(dir), &data)
}

impl Index {
    pub(super) fn validate_erasing(&self) -> io::Result<()> {
        if !self.erasing.is_empty()
            && (self.joining
                || self.erasing.iter().any(|id| !is_lid(id) && !is_pn(id))
                || self.chats.iter().any(|row| self.erasing.contains(&row.id))
                || self.merged_lids.iter().any(|(lid, receipt)| {
                    self.erasing.contains(lid) || self.erasing.contains(&receipt.destination)
                }))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    pub(super) fn resume_joins(&mut self, dir: &Path) -> io::Result<()> {
        let plans = serde_json::from_slice::<Vec<PendingJoin>>(&fs::read(log_path(dir))?)
            .map_err(io::Error::other)?;
        if plans.is_empty() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut targets = std::collections::HashSet::new();
        let mut sources = std::collections::HashSet::new();
        for plan in plans {
            if !targets.insert(plan.row.id.clone())
                || plan.routes.keys().any(|lid| !sources.insert(lid.clone()))
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if !self.erasing.contains(&plan.row.id) {
                self.resume_join(dir, plan)?;
            }
        }
        self.joining = false;
        Ok(())
    }

    fn resume_join(&mut self, dir: &Path, mut plan: PendingJoin) -> io::Result<()> {
        let destination = plan.row.id.clone();
        let destination = destination.as_str();
        if !is_pn(destination)
            || plan.routes.is_empty()
            || plan
                .routes
                .iter()
                .any(|(lid, pn)| !is_lid(lid) || !is_pn(pn))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let path = dir
            .join(MSGS_DIR)
            .join(format!("{}.json", file_key(destination)));
        let current = fingerprint(&path)?;
        if current.as_ref() != Some(&plan.after) {
            // A troca não chegou a acontecer. Outra versão ou uma perda
            // de arquivo não autoriza reaproveitar nem remover a origem.
            return if current == plan.before {
                Ok(())
            } else {
                Err(io::ErrorKind::InvalidData.into())
            };
        }
        blocks::read_existing(&path)?;
        // Uma tranca pode ter sido acrescentada depois de preparar a troca.
        self.chats.retain(|row| {
            if row.id == destination || plan.routes.contains_key(&row.id) {
                plan.row.locked |= row.locked;
                false
            } else {
                true
            }
        });
        self.chats.push(plan.row);
        for (lid, route) in plan.routes {
            self.lid_pn.insert(lid.clone(), route.clone());
            self.merged_lids.insert(
                lid,
                MergeReceipt {
                    destination: destination.to_owned(),
                    route,
                },
            );
        }
        Ok(())
    }
}

impl Store {
    /// Excluir é diferente de perder o destino. A intenção vale para
    /// todas as origens daquela união, inclusive se a remoção falhar.
    pub(super) fn erase_join(&mut self, chat: &str) -> bool {
        let mut ids: Vec<_> = self
            .merging
            .iter()
            .filter(|(_, to)| to.as_str() == chat)
            .map(|(lid, _)| lid.clone())
            .collect();
        ids.extend(
            self.merged_lids
                .iter()
                .filter(|(_, r)| r.destination == chat)
                .map(|(lid, _)| lid.clone()),
        );
        if ids.is_empty()
            && !self.erasing.contains(chat)
            && !self.join_log.contains_key(chat)
            && !(self.recovered_index.is_some() && is_pn(chat))
        {
            return false;
        }
        ids.push(chat.to_owned());
        for id in ids {
            self.merging.remove(&id);
            self.merged_lids.remove(&id);
            self.published_joins.remove(&id);
            self.pending_locks.remove(&id);
            self.unreadable.remove(&id);
            self.erasing.insert(id);
        }
        true
    }

    /// Antes de remover qualquer arquivo, confirme o cancelamento da
    /// união. Até retirar a marca, não publique chegadas nos mesmos caminhos.
    pub(super) fn finish_erasing(&mut self) -> io::Result<()> {
        if self.erasing.is_empty() {
            return Ok(());
        }
        let mut index = Self::read_index(&self.dir)?;
        index.erasing.extend(self.erasing.iter().cloned());
        if index.joining {
            index.resume_joins(&self.dir)?;
        }
        index.chats.retain(|row| !index.erasing.contains(&row.id));
        index.merged_lids.retain(|lid, r| {
            !index.erasing.contains(lid) && !index.erasing.contains(&r.destination)
        });
        for id in &index.erasing {
            if let Some(pn) = self.lid_pn.get(id) {
                index.lid_pn.insert(id.clone(), pn.clone());
            }
        }
        index.validate_erasing()?;
        let path = self.dir.join(INDEX_FILE);
        write_atomic(
            &path,
            &serde_json::to_vec(&index).map_err(io::Error::other)?,
        )?;
        self.recovered_index = None;
        self.join_log.clear();
        for id in &index.erasing {
            blocks::remove(&self.msgs_path(id))?;
        }
        index.erasing.clear();
        write_atomic(
            &path,
            &serde_json::to_vec(&index).map_err(io::Error::other)?,
        )?;
        self.needs_first_rows = index.chats.is_empty();
        self.erasing.clear();
        Ok(())
    }

    pub(super) fn expects_destination(&self, chat: &str) -> bool {
        self.published_joins.contains(chat)
            || self
                .merged_lids
                .values()
                .any(|receipt| receipt.destination == chat)
    }

    pub(super) fn remove_join_log(&mut self) -> io::Result<()> {
        match fs::remove_file(log_path(&self.dir)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => self.cleanup_join_log = false,
        }
        Ok(())
    }

    pub(super) fn prepare_join(
        &self,
        log: &mut JoinLog,
        destination: &str,
        head: &[u8],
    ) -> io::Result<()> {
        if let Some(record) = log.get(destination) {
            // Duas trocas do mesmo destino no mesmo ciclo. Confirme a
            // anterior antes de substituir a sua prova no diário.
            let mut index = Self::read_index(&self.dir)?;
            let prior = serde_json::from_slice(record).map_err(io::Error::other)?;
            index.resume_join(&self.dir, prior)?;
            let data = serde_json::to_vec(&index).map_err(io::Error::other)?;
            write_atomic(&self.dir.join(INDEX_FILE), &data)?;
        }
        let before = fingerprint(&self.msgs_path(destination))?;
        if before.is_none() && self.expects_destination(destination) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let routes = self
            .merging
            .iter()
            .filter(|(_, to)| to.as_str() == destination)
            .map(|(lid, _)| {
                let pn = self.lid_pn.get(lid).ok_or(io::ErrorKind::InvalidData)?;
                Ok((lid.clone(), pn.clone()))
            })
            .collect::<io::Result<_>>()?;
        let record = PendingJoin {
            before,
            after: blocks::digest(head),
            row: self
                .chats
                .get(destination)
                .ok_or(io::ErrorKind::InvalidData)?
                .clone(),
            routes,
        };
        let first = log.is_empty();
        let prior = log.insert(
            destination.to_owned(),
            serde_json::to_vec(&record).map_err(io::Error::other)?,
        );
        let prepared = persist(log, &self.dir).and_then(|()| {
            // O primeiro registro precisa estar completo antes de o
            // índice reconhecer o diário. Uma sobra inativa não é lida.
            if first {
                let mut index = Self::read_index(&self.dir)?;
                index.joining = true;
                let data = serde_json::to_vec(&index).map_err(io::Error::other)?;
                write_atomic(&self.dir.join(INDEX_FILE), &data)?;
            }
            Ok(())
        });
        if prepared.is_err() {
            if let Some(old) = prior {
                log.insert(destination.to_owned(), old);
            } else {
                log.remove(destination);
            }
        }
        prepared
    }
}
