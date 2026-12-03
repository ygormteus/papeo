//! Regras do e-mail guardado para ler sem rede (spec 42), sem disco nem
//! cifra: o formato da mensagem guardada, o índice por conta, os limites
//! (200 mensagens e 200 MB por conta, 2 MB por mensagem, 10 MB por anexo),
//! a ordem de saída e as limpezas (60 dias, geração trocada, apagada no
//! servidor). O relógio vem de quem chama (segundos Unix), para os testes.
//! Guardar, cifrar e apagar arquivos fica em `src-tauri/src/mail_offline.rs`.

use crate::mailbox::{MessageView, SANITIZER_VERSION};
use serde::{Deserialize, Serialize};

/// Versão do formato (mensagem e índice). Outra: tratada como não guardada.
pub const VERSION: u32 = 1;
/// Mensagens por conta (R4).
pub const MAX_MESSAGES: usize = 200;
/// Bytes por conta, mensagens e anexos juntos (R4, R24).
pub const MAX_BYTES: u64 = 200 * 1024 * 1024;
/// Mensagem limpa acima disto não é guardada (R4).
pub const MAX_MESSAGE: u64 = 2 * 1024 * 1024;
/// Anexo acima disto fica só com nome e tamanho (R24).
pub const MAX_ATTACHMENT: u64 = 10 * 1024 * 1024;
/// No adiantamento, só anexos até este tamanho (R24).
pub const PREFETCH_ATTACHMENT: u64 = 2 * 1024 * 1024;
/// Mensagens mais novas da Caixa de Entrada adiantadas (R3).
pub const PREFETCH: usize = 20;
/// Sem leitura há este tempo: sai na próxima abertura com rede (R5).
pub const MAX_AGE: i64 = 60 * 24 * 60 * 60;

/// Uma mensagem guardada (o que vai cifrado em cada arquivo).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredMessage {
    pub version: u32,
    /// `usuário@servidor:porta` de quem guardou.
    pub account: String,
    pub folder: String,
    /// Geração da pasta (UIDVALIDITY).
    pub validity: u32,
    pub uid: u32,
    pub saved_at: i64,
    pub sanitizer_version: u32,
    pub view: MessageView,
}

impl StoredMessage {
    pub fn new(
        account: &str,
        folder: &str,
        validity: u32,
        uid: u32,
        now: i64,
        view: MessageView,
    ) -> Self {
        let mut view = view;
        // Marcas só da resposta: não vão para o disco.
        view.offline = false;
        view.saved_at = None;
        view.attachments.iter_mut().for_each(|a| a.stored = false);
        Self {
            version: VERSION,
            account: account.to_owned(),
            folder: folder.to_owned(),
            validity,
            uid,
            saved_at: now,
            sanitizer_version: SANITIZER_VERSION,
            view,
        }
    }

    /// Serve para esta conta, pasta, geração e UID, no formato e na limpeza
    /// atuais (R10, R22). Senão, é como se não estivesse guardada.
    pub fn valid_for(&self, account: &str, folder: &str, validity: u32, uid: u32) -> bool {
        self.version == VERSION
            && self.sanitizer_version == SANITIZER_VERSION
            && self.account == account
            && self.folder == folder
            && self.validity == validity
            && self.uid == uid
            && self.view.uid == uid
    }
}

/// Cabe no limite de uma mensagem (R4, R6).
pub fn fits_message(bytes: u64) -> bool {
    bytes <= MAX_MESSAGE
}

/// Anexo que vale guardar; `prefetch`: no adiantamento (R24).
pub fn fits_attachment(bytes: u64, prefetch: bool) -> bool {
    bytes > 0
        && bytes
            <= if prefetch {
                PREFETCH_ATTACHMENT
            } else {
                MAX_ATTACHMENT
            }
}

/// No adiantamento, os anexos só vêm baixando a mensagem inteira: vale até
/// este tamanho no servidor (anexo de 2 MB em base64 mais 1 MB de resto).
/// Maior, os anexos ficam para quando a pessoa abrir (R24).
pub fn prefetch_fetch_fits(message_size: u64) -> bool {
    message_size <= PREFETCH_ATTACHMENT / 3 * 4 + 1024 * 1024
}

/// Anexo guardado: tamanho e SHA-256 conferidos ao usar (R25).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredAttachment {
    pub index: u32,
    /// Nome do arquivo (para salvar sem abrir a mensagem guardada).
    pub name: String,
    /// Tamanho do anexo (sem a cifra).
    pub size: u64,
    /// SHA-256 do anexo, em hexadecimal.
    pub sha256: String,
    /// Tamanho do arquivo cifrado (conta no limite da conta).
    pub disk: u64,
}

/// Uma mensagem no índice da conta.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    pub folder: String,
    pub validity: u32,
    pub uid: u32,
    /// Nome do arquivo (hash de pasta, geração e UID; sem extensão).
    pub file: String,
    /// Tamanho do arquivo cifrado da mensagem.
    pub size: u64,
    pub saved_at: i64,
    /// Última leitura (a ordem de saída, R4, e a idade, R5).
    pub read_at: i64,
    pub attachments: Vec<StoredAttachment>,
}

impl Entry {
    /// Espaço no disco: a mensagem e os anexos dela.
    pub fn bytes(&self) -> u64 {
        self.size + self.attachments.iter().map(|a| a.disk).sum::<u64>()
    }

    fn is(&self, folder: &str, validity: u32, uid: u32) -> bool {
        self.folder == folder && self.validity == validity && self.uid == uid
    }
}

/// Mensagens guardadas de uma conta (vai cifrado em `index.bin`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OfflineIndex {
    pub version: u32,
    pub account: String,
    pub entries: Vec<Entry>,
}

/// UIDs guardados de uma pasta, numa geração (para os ícones da lista).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredUids {
    pub folder: String,
    pub validity: u32,
    pub uids: Vec<u32>,
}

impl OfflineIndex {
    pub fn new(account: &str) -> Self {
        Self {
            version: VERSION,
            account: account.to_owned(),
            entries: Vec::new(),
        }
    }

    /// Índice de outra conta ou de outro formato: não vale (quem chama apaga
    /// os arquivos dele e começa um novo).
    pub fn valid_for(&self, account: &str) -> bool {
        self.version == VERSION && self.account == account
    }

    pub fn find(&self, folder: &str, validity: u32, uid: u32) -> Option<&Entry> {
        self.entries.iter().find(|e| e.is(folder, validity, uid))
    }

    pub fn find_mut(&mut self, folder: &str, validity: u32, uid: u32) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|e| e.is(folder, validity, uid))
    }

    pub fn total(&self) -> u64 {
        self.entries.iter().map(Entry::bytes).sum()
    }

    pub fn remove(&mut self, folder: &str, validity: u32, uid: u32) -> Option<Entry> {
        let at = self
            .entries
            .iter()
            .position(|e| e.is(folder, validity, uid))?;
        Some(self.entries.remove(at))
    }

    /// Insere ou troca a mensagem (anexos já guardados ficam) e devolve as
    /// que saíram pelos limites (R4): as lidas há mais tempo primeiro, nunca
    /// a que acabou de entrar.
    pub fn put(&mut self, entry: Entry) -> Vec<Entry> {
        let (folder, validity, uid) = (entry.folder.clone(), entry.validity, entry.uid);
        match self.find_mut(&folder, validity, uid) {
            Some(old) => {
                let attachments = std::mem::take(&mut old.attachments);
                *old = Entry {
                    attachments,
                    ..entry
                };
            }
            None => self.entries.push(entry),
        }
        self.evict(&folder, validity, uid)
    }

    /// Aplica os limites da conta poupando `(folder, validity, uid)`.
    pub fn evict(&mut self, folder: &str, validity: u32, uid: u32) -> Vec<Entry> {
        let mut out = Vec::new();
        while self.entries.len() > MAX_MESSAGES || self.total() > MAX_BYTES {
            let oldest = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.is(folder, validity, uid))
                .min_by_key(|(_, e)| (e.read_at, e.saved_at))
                .map(|(i, _)| i);
            match oldest {
                Some(i) => out.push(self.entries.remove(i)),
                None => break,
            }
        }
        out
    }

    /// Sem leitura há mais de 60 dias (R5).
    pub fn expired(&mut self, now: i64) -> Vec<Entry> {
        self.take(|e| now - e.read_at.max(e.saved_at) > MAX_AGE)
    }

    /// Todas as de uma pasta (a geração mudou no servidor, R11).
    pub fn drop_folder(&mut self, folder: &str) -> Vec<Entry> {
        self.take(|e| e.folder == folder)
    }

    /// Lista nova do servidor (primeira leva, sem busca nem filtro): saem as
    /// guardadas da pasta em outra geração (R11) e as que estariam na faixa
    /// de UIDs da leva e não vieram (excluídas ou movidas em outro aparelho,
    /// R12).
    pub fn drop_missing(&mut self, folder: &str, validity: u32, uids: &[u32]) -> Vec<Entry> {
        let range = uids.iter().min().zip(uids.iter().max());
        self.take(|e| {
            e.folder == folder
                && (e.validity != validity
                    || range.is_some_and(|(lo, hi)| {
                        (*lo..=*hi).contains(&e.uid) && !uids.contains(&e.uid)
                    }))
        })
    }

    fn take(&mut self, gone: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        let (out, keep) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|e| gone(e));
        self.entries = keep;
        out
    }

    /// UIDs guardados por pasta e geração.
    pub fn uids(&self) -> Vec<StoredUids> {
        let mut out: Vec<StoredUids> = Vec::new();
        for e in &self.entries {
            match out
                .iter_mut()
                .find(|s| s.folder == e.folder && s.validity == e.validity)
            {
                Some(s) => s.uids.push(e.uid),
                None => out.push(StoredUids {
                    folder: e.folder.clone(),
                    validity: e.validity,
                    uids: vec![e.uid],
                }),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mailbox::Attachment;

    fn entry(uid: u32, read_at: i64, size: u64) -> Entry {
        Entry {
            folder: "INBOX".into(),
            validity: 7,
            uid,
            file: format!("f{uid}"),
            size,
            saved_at: read_at,
            read_at,
            attachments: Vec::new(),
        }
    }

    #[test]
    fn evicts_oldest_read_first() {
        let mut index = OfflineIndex::new("ana@imap.x:993");
        for uid in 1..=MAX_MESSAGES as u32 {
            assert!(index.put(entry(uid, 1000 + uid as i64, 10)).is_empty());
        }
        // Lida agora há pouco: a 1 sobe e a 2 passa a ser a mais antiga.
        let mut again = entry(1, 5000, 10);
        again.saved_at = 1001;
        assert!(index.put(again).is_empty());
        let out = index.put(entry(900, 6000, 10));
        assert_eq!(out.iter().map(|e| e.uid).collect::<Vec<_>>(), vec![2]);
        assert_eq!(index.entries.len(), MAX_MESSAGES);
        // A que acabou de entrar nunca sai por causa dela mesma, mesmo sendo
        // a de leitura mais antiga e passando sozinha do limite de bytes.
        let mut big = entry(901, 1, MAX_BYTES);
        big.attachments.push(StoredAttachment {
            index: 0,
            name: "a".into(),
            size: 5,
            sha256: "x".into(),
            disk: 5,
        });
        let out = index.put(big);
        assert_eq!(out.len(), MAX_MESSAGES);
        assert_eq!(index.entries.len(), 1);
        assert_eq!(index.entries[0].uid, 901);
        // Os bytes contam os anexos (R24).
        assert_eq!(index.total(), MAX_BYTES + 5);
    }

    #[test]
    fn put_keeps_stored_attachments() {
        let mut index = OfflineIndex::new("a");
        let mut first = entry(1, 10, 10);
        first.attachments.push(StoredAttachment {
            index: 0,
            name: "a".into(),
            size: 3,
            sha256: "abc".into(),
            disk: 40,
        });
        index.put(first);
        index.put(entry(1, 20, 12));
        let e = index.find("INBOX", 7, 1).unwrap();
        assert_eq!((e.read_at, e.size, e.attachments.len()), (20, 12, 1));
        assert_eq!(index.total(), 52);
    }

    #[test]
    fn drops_over_two_megabytes() {
        assert!(fits_message(MAX_MESSAGE));
        assert!(!fits_message(MAX_MESSAGE + 1));
        assert!(fits_attachment(MAX_ATTACHMENT, false));
        assert!(!fits_attachment(MAX_ATTACHMENT + 1, false));
        assert!(fits_attachment(PREFETCH_ATTACHMENT, true));
        assert!(!fits_attachment(PREFETCH_ATTACHMENT + 1, true));
        assert!(!fits_attachment(0, false));
        // Baixo (g) da revisão: o adiantamento não baixa mensagem grande.
        assert!(prefetch_fetch_fits(512 * 1024));
        assert!(prefetch_fetch_fits(
            PREFETCH_ATTACHMENT / 3 * 4 + 1024 * 1024
        ));
        assert!(!prefetch_fetch_fits(20 * 1024 * 1024));
    }

    #[test]
    fn old_reads_expire() {
        let mut index = OfflineIndex::new("a");
        index.put(entry(1, 0, 1));
        index.put(entry(2, MAX_AGE, 1));
        let gone = index.expired(MAX_AGE + 1);
        assert_eq!(gone.iter().map(|e| e.uid).collect::<Vec<_>>(), vec![1]);
        assert_eq!(index.entries.len(), 1);
    }

    #[test]
    fn other_generation_is_not_valid() {
        let view = MessageView {
            uid: 5,
            subject: "Oi".into(),
            offline: true,
            saved_at: Some(3),
            attachments: vec![Attachment {
                index: 0,
                name: "a.pdf".into(),
                stored: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let stored = StoredMessage::new("ana@imap.x:993", "INBOX", 7, 5, 100, view);
        // Marcas da resposta não vão para o disco.
        assert!(!stored.view.offline && stored.view.saved_at.is_none());
        assert!(!stored.view.attachments[0].stored);
        assert!(stored.valid_for("ana@imap.x:993", "INBOX", 7, 5));
        assert!(!stored.valid_for("ana@imap.x:993", "INBOX", 8, 5));
        assert!(!stored.valid_for("bia@imap.x:993", "INBOX", 7, 5));
        assert!(!stored.valid_for("ana@imap.x:993", "Arquivo", 7, 5));
        assert!(!stored.valid_for("ana@imap.x:993", "INBOX", 7, 6));
        let mut newer = stored.clone();
        newer.version = VERSION + 1;
        assert!(!newer.valid_for("ana@imap.x:993", "INBOX", 7, 5));
        let mut cleaned = stored.clone();
        cleaned.sanitizer_version = SANITIZER_VERSION + 1;
        assert!(!cleaned.valid_for("ana@imap.x:993", "INBOX", 7, 5));
        let index = OfflineIndex::new("ana@imap.x:993");
        assert!(index.valid_for("ana@imap.x:993"));
        assert!(!index.valid_for("bia@imap.x:993"));
    }

    #[test]
    fn deleted_in_range_is_dropped() {
        let mut index = OfflineIndex::new("a");
        for uid in [3, 10, 12, 20, 40] {
            index.put(entry(uid, uid as i64, 1));
        }
        let mut other = entry(11, 1, 1);
        other.folder = "Arquivo".into();
        index.put(other);
        let mut old_gen = entry(15, 1, 1);
        old_gen.validity = 6;
        index.put(old_gen);
        // Leva com 10..=30: a 12 e a 20 sumiram no servidor; a 3 (abaixo) e
        // a 40 (acima) ficam; a 15 é de outra geração da pasta (R11).
        let gone = index.drop_missing("INBOX", 7, &[30, 25, 11, 10]);
        let mut uids: Vec<_> = gone.iter().map(|e| e.uid).collect();
        uids.sort();
        assert_eq!(uids, vec![12, 15, 20]);
        let left: Vec<_> = index.entries.iter().map(|e| e.uid).collect();
        assert_eq!(left, vec![3, 10, 40, 11]);
        // Leva vazia: só a geração conta.
        assert!(index.drop_missing("INBOX", 7, &[]).is_empty());
        assert_eq!(index.drop_folder("Arquivo").len(), 1);
        let ids = index.uids();
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0].uids, vec![3, 10, 40]);
    }

    #[test]
    fn message_view_round_trips_and_reads_old_file() {
        let view = MessageView {
            uid: 9,
            subject: "Código".into(),
            html: Some("<p>oi</p>".into()),
            text: "oi".into(),
            attachments: vec![Attachment {
                index: 1,
                name: "a.pdf".into(),
                mime: "application/pdf".into(),
                size: 10,
                stored: false,
            }],
            seen: true,
            ..Default::default()
        };
        let stored = StoredMessage::new("a", "INBOX", 1, 9, 50, view);
        let json = serde_json::to_vec(&stored).unwrap();
        let back: StoredMessage = serde_json::from_slice(&json).unwrap();
        assert_eq!(back, stored);
        // Arquivo de uma versão anterior do próprio formato, com campos a
        // menos: abre com o que faltar vazio.
        let old: StoredMessage = serde_json::from_str(
            r#"{"version":1,"account":"a","folder":"INBOX","validity":1,"uid":9,
                "savedAt":50,"sanitizerVersion":1,"view":{"uid":9,"subject":"Oi",
                "attachments":[{"index":0,"name":"x"}]}}"#,
        )
        .unwrap();
        assert!(old.valid_for("a", "INBOX", 1, 9));
        assert_eq!(old.view.subject, "Oi");
        assert_eq!(old.view.attachments[0].size, 0);
        assert!(old.view.html.is_none());
    }
}
