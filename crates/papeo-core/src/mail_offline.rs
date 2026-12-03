//! Regras do e-mail guardado para ler sem rede (specs 42 e 49), sem disco
//! nem cifra: o formato da mensagem guardada, o índice por conta, a cota
//! escolhida pela pessoa (total ou por conta, spec 49), os limites por item
//! (2 MB por mensagem, 10 MB por anexo), a ordem de saída e as limpezas
//! (geração trocada, apagada no servidor). O relógio vem de quem chama
//! (segundos Unix), para os testes. Guardar, cifrar e apagar arquivos fica
//! em `src-tauri/src/mail_offline.rs`.

use crate::mailbox::{MessageView, SANITIZER_VERSION};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Versão do formato (mensagem e índice). Outra: tratada como não guardada.
pub const VERSION: u32 = 1;
/// Teto interno de mensagens por conta (spec 49, R4): o índice cifrado é
/// lido inteiro a cada operação.
pub const MAX_ENTRIES: usize = 10_000;
/// Cotas que a pessoa pode escolher, em MB (spec 49, R2 e R3).
pub const QUOTA_CHOICES_MB: [u32; 7] = [100, 200, 500, 1024, 2048, 5120, 10240];
/// Cota de uma conta sem escolha (o limite da spec 42).
pub const DEFAULT_QUOTA_MB: u32 = 200;
/// Com menos que isto livre no disco, nada é guardado (spec 49, R11).
pub const MIN_FREE_DISK: u64 = 1024 * 1024 * 1024;
/// Mensagem limpa acima disto não é guardada (spec 42, R4).
pub const MAX_MESSAGE: u64 = 2 * 1024 * 1024;
/// Anexo acima disto fica só com nome e tamanho (spec 42, R24).
pub const MAX_ATTACHMENT: u64 = 10 * 1024 * 1024;
/// No adiantamento, só anexos até este tamanho (spec 42, R24).
pub const PREFETCH_ATTACHMENT: u64 = 2 * 1024 * 1024;

const MB: u64 = 1024 * 1024;

/// Como a cota vale (spec 49, R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuotaMode {
    /// Uma cota para a soma de todas as contas.
    Total,
    /// Uma cota por conta (padrão: o comportamento da spec 42).
    #[default]
    PerAccount,
}

/// Espaço do e-mail sem rede escolhido pela pessoa (spec 49). Vai no backup
/// e na sincronização com as preferências (R15); valores fora da lista
/// valem como o mais próximo dela abaixo (`snap`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OfflineQuota {
    pub mode: QuotaMode,
    /// Cota do modo total, em MB.
    pub total_mb: u32,
    /// Cota de cada conta (id do serviço → MB) no modo por conta.
    pub accounts: BTreeMap<String, u32>,
}

impl Default for OfflineQuota {
    fn default() -> Self {
        Self {
            mode: QuotaMode::PerAccount,
            total_mb: DEFAULT_QUOTA_MB,
            accounts: BTreeMap::new(),
        }
    }
}

/// O valor da lista mais próximo abaixo de `mb` (o menor, se abaixo de
/// todos).
pub fn snap(mb: u32) -> u32 {
    QUOTA_CHOICES_MB
        .iter()
        .rev()
        .copied()
        .find(|c| *c <= mb)
        .unwrap_or(QUOTA_CHOICES_MB[0])
}

/// Cota inicial do modo total (R2): a menor da lista em que caiba `sum_mb`,
/// no máximo a maior.
pub fn total_for(sum_mb: u64) -> u32 {
    QUOTA_CHOICES_MB
        .iter()
        .copied()
        .find(|c| u64::from(*c) >= sum_mb)
        .unwrap_or(QUOTA_CHOICES_MB[QUOTA_CHOICES_MB.len() - 1])
}

impl OfflineQuota {
    /// Cota de uma conta no modo por conta, em MB.
    pub fn account_mb(&self, id: &str) -> u32 {
        snap(self.accounts.get(id).copied().unwrap_or(DEFAULT_QUOTA_MB))
    }

    /// Bytes que valem para a conta `id` sozinha: a cota dela, ou a total
    /// (nenhuma conta passa da total).
    pub fn limit_for(&self, id: &str) -> u64 {
        match self.mode {
            QuotaMode::Total => u64::from(snap(self.total_mb)) * MB,
            QuotaMode::PerAccount => u64::from(self.account_mb(id)) * MB,
        }
    }

    /// Valores na lista e só as contas de `ids` (a de uma conta removida
    /// sai, R15).
    pub fn sanitized(mut self, ids: &[&str]) -> Self {
        self.total_mb = snap(self.total_mb);
        self.accounts.retain(|id, _| ids.contains(&id.as_str()));
        for mb in self.accounts.values_mut() {
            *mb = snap(*mb);
        }
        self
    }
}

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
    /// Última leitura (a ordem de saída das abertas, spec 49 R5).
    pub read_at: i64,
    pub attachments: Vec<StoredAttachment>,
    /// A pessoa abriu (`false`: adiantada e nunca aberta, spec 49 R5).
    /// Índice antigo, sem o campo: aberta (spec 49, Dados persistidos).
    #[serde(default = "opened_default")]
    pub opened: bool,
    /// Data da mensagem (segundos Unix; 0: desconhecida, vale `saved_at`).
    pub date: i64,
}

fn opened_default() -> bool {
    true
}

/// Uma mensagem guardada: pasta, geração e UID.
pub type Key = (String, u32, u32);

/// Ordem de saída (spec 49, R5): primeiro as adiantadas nunca abertas, da
/// mais antiga (data da mensagem) para a mais nova; depois as abertas, da
/// lida há mais tempo. Menor sai antes.
pub fn eviction_order(e: &Entry) -> (bool, i64, i64) {
    let when = if e.opened {
        e.read_at
    } else if e.date > 0 {
        e.date
    } else {
        e.saved_at
    };
    (e.opened, when, e.saved_at)
}

/// O que sai para caber em `limit` bytes, somando as contas de `accounts`
/// (uma conta só, ou todas no modo total, R6), e no teto de `MAX_ENTRIES`
/// por conta (R4), na ordem de R5. `keep`: (conta, pasta, geração, UID)
/// que nunca sai por causa dela mesma.
pub fn overflow(
    accounts: &[(&str, &OfflineIndex)],
    limit: u64,
    keep: Option<(&str, &str, u32, u32)>,
) -> Vec<(String, Key)> {
    let kept = |id: &str, e: &Entry| keep.is_some_and(|(k, f, v, u)| k == id && e.is(f, v, u));
    let mut out: Vec<(String, Key)> = Vec::new();
    let gone = |id: &str, e: &Entry| (id.to_owned(), (e.folder.clone(), e.validity, e.uid));
    // Teto de mensagens, conta por conta.
    for (id, index) in accounts {
        let extra = index.entries.len().saturating_sub(MAX_ENTRIES);
        if extra == 0 {
            continue;
        }
        let mut cands: Vec<&Entry> = index.entries.iter().filter(|e| !kept(id, e)).collect();
        cands.sort_by_key(|e| eviction_order(e));
        out.extend(cands.into_iter().take(extra).map(|e| gone(id, e)));
    }
    let left = |id: &str, e: &Entry| !out.iter().any(|(o, (f, v, u))| o == id && e.is(f, *v, *u));
    let mut total: u64 = accounts
        .iter()
        .flat_map(|(id, i)| i.entries.iter().map(move |e| (*id, e)))
        .filter(|(id, e)| left(id, e))
        .map(|(_, e)| e.bytes())
        .sum();
    if total <= limit {
        return out;
    }
    let mut cands: Vec<(&str, &Entry)> = accounts
        .iter()
        .flat_map(|(id, i)| i.entries.iter().map(move |e| (*id, e)))
        .filter(|(id, e)| left(id, e) && !kept(id, e))
        .collect();
    cands.sort_by_key(|(_, e)| eviction_order(e));
    let mut more = Vec::new();
    for (id, e) in cands {
        if total <= limit {
            break;
        }
        total -= e.bytes();
        more.push(gone(id, e));
    }
    out.extend(more);
    out
}

/// O que sai de cada conta para caber na cota (R5–R7): no modo total, entre
/// todas juntas; no modo por conta, cada uma na sua.
pub fn plan(
    quota: &OfflineQuota,
    accounts: &[(&str, &OfflineIndex)],
    keep: Option<(&str, &str, u32, u32)>,
) -> Vec<(String, Key)> {
    match quota.mode {
        QuotaMode::Total => overflow(accounts, quota.limit_for(""), keep),
        QuotaMode::PerAccount => accounts
            .iter()
            .flat_map(|(id, index)| overflow(&[(id, index)], quota.limit_for(id), keep))
            .collect(),
    }
}

/// Anexo no adiantamento: só o que cabe no que falta da cota, sem tirar
/// nada (spec 49, R10): `used` já guardado (da conta ou de todas, conforme
/// o modo), `count` mensagens da conta.
pub fn prefetch_fits(used: u64, limit: u64, count: usize, next: u64) -> bool {
    count < MAX_ENTRIES && used.saturating_add(next) <= limit
}

/// Adiantadas nunca abertas mais antigas que `date` (a data da candidata),
/// na ordem de saída: as únicas que o adiantamento pode tirar (spec 49,
/// R10). Candidata sem data: nenhuma.
fn older_unopened(index: &OfflineIndex, date: i64) -> Vec<&Entry> {
    if date <= 0 {
        return Vec::new();
    }
    let mut out: Vec<&Entry> = index
        .entries
        .iter()
        .filter(|e| !e.opened && eviction_order(e).1 < date)
        .collect();
    out.sort_by_key(|e| eviction_order(e));
    out
}

/// Espaço que o adiantamento tem para uma mensagem de data `date` na conta
/// (spec 49, R10): o que falta da cota (`others`: o guardado das outras
/// contas no modo total) mais as adiantadas nunca abertas mais antigas que
/// ela. 0 no teto de mensagens sem nada a tirar.
pub fn prefetch_room(index: &OfflineIndex, others: u64, limit: u64, date: i64) -> u64 {
    let older = older_unopened(index, date);
    if index.entries.len() >= MAX_ENTRIES && older.is_empty() {
        return 0;
    }
    // Uso acima da cota (modo total) conta como déficit.
    let older: u64 = older.iter().map(|e| e.bytes()).sum();
    limit
        .saturating_add(older)
        .saturating_sub(index.total().saturating_add(others))
}

/// O que o adiantamento tira para guardar `next` bytes de data `date`
/// (spec 49, R10): só adiantadas nunca abertas mais antigas que ela, na
/// ordem de saída. `None`: não cabe nem assim (o adiantamento para).
pub fn prefetch_make_room(
    index: &OfflineIndex,
    others: u64,
    limit: u64,
    next: u64,
    date: i64,
) -> Option<Vec<Key>> {
    let mut used = index.total().saturating_add(others);
    let mut count = index.entries.len();
    let mut older = older_unopened(index, date).into_iter();
    let mut out = Vec::new();
    while used.saturating_add(next) > limit || count >= MAX_ENTRIES {
        let e = older.next()?;
        used = used.saturating_sub(e.bytes());
        count -= 1;
        out.push((e.folder.clone(), e.validity, e.uid));
    }
    Some(out)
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

    /// Insere ou troca a mensagem (anexos já guardados ficam; aberta uma
    /// vez, continua aberta) e devolve as que saíram para caber em `limit`
    /// (spec 49, R5): nunca a que acabou de entrar.
    pub fn put(&mut self, entry: Entry, limit: u64) -> Vec<Entry> {
        let (folder, validity, uid) = (entry.folder.clone(), entry.validity, entry.uid);
        match self.find_mut(&folder, validity, uid) {
            Some(old) => {
                let attachments = std::mem::take(&mut old.attachments);
                let opened = old.opened || entry.opened;
                *old = Entry {
                    attachments,
                    opened,
                    ..entry
                };
            }
            None => self.entries.push(entry),
        }
        self.evict(&folder, validity, uid, limit)
    }

    /// Aplica a cota `limit` e o teto da conta poupando
    /// `(folder, validity, uid)`.
    pub fn evict(&mut self, folder: &str, validity: u32, uid: u32, limit: u64) -> Vec<Entry> {
        let keys: Vec<Key> = overflow(&[("", self)], limit, Some(("", folder, validity, uid)))
            .into_iter()
            .map(|(_, k)| k)
            .collect();
        self.remove_keys(&keys)
    }

    /// Tira as mensagens de `keys` e devolve as que estavam.
    pub fn remove_keys(&mut self, keys: &[Key]) -> Vec<Entry> {
        self.take(|e| keys.iter().any(|(f, v, u)| e.is(f, *v, *u)))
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
            opened: true,
            date: 0,
        }
    }

    const BIG: u64 = u64::MAX;

    #[test]
    fn evicts_oldest_read_first() {
        let limit = 100;
        let mut index = OfflineIndex::new("ana@imap.x:993");
        for uid in 1..=10 {
            assert!(index
                .put(entry(uid, 1000 + uid as i64, 10), limit)
                .is_empty());
        }
        // Lida agora há pouco: a 1 sobe e a 2 passa a ser a mais antiga.
        let mut again = entry(1, 5000, 10);
        again.saved_at = 1001;
        assert!(index.put(again, limit).is_empty());
        let out = index.put(entry(900, 6000, 10), limit);
        assert_eq!(out.iter().map(|e| e.uid).collect::<Vec<_>>(), vec![2]);
        assert_eq!(index.entries.len(), 10);
        // A que acabou de entrar nunca sai por causa dela mesma, mesmo sendo
        // a de leitura mais antiga e passando sozinha da cota.
        let mut big = entry(901, 1, limit);
        big.attachments.push(StoredAttachment {
            index: 0,
            name: "a".into(),
            size: 5,
            sha256: "x".into(),
            disk: 5,
        });
        let out = index.put(big, limit);
        assert_eq!(out.len(), 10);
        assert_eq!(index.entries.len(), 1);
        assert_eq!(index.entries[0].uid, 901);
        // Os bytes contam os anexos (spec 42, R24).
        assert_eq!(index.total(), limit + 5);
    }

    /// Spec 49, R5: adiantadas nunca abertas saem antes (a mais antiga
    /// primeiro, pela data da mensagem); depois as abertas, pela leitura.
    #[test]
    fn prefetched_unopened_leave_first() {
        let mut index = OfflineIndex::new("a");
        let mut read_old = entry(1, 10, 10);
        read_old.date = 1;
        index.put(read_old, BIG);
        for (uid, date) in [(2, 500), (3, 300), (4, 0)] {
            let mut e = entry(uid, 0, 10);
            e.opened = false;
            e.date = date;
            e.saved_at = 900;
            index.put(e, BIG);
        }
        // A 4 não tem data: vale o `saved_at` (900).
        let order: Vec<u32> = overflow(&[("a", &index)], 0, None)
            .into_iter()
            .map(|(_, k)| k.2)
            .collect();
        assert_eq!(order, vec![3, 2, 4, 1]);
        let gone = index.put(entry(5, 2000, 10), 30);
        let mut uids: Vec<u32> = gone.iter().map(|e| e.uid).collect();
        uids.sort();
        assert_eq!(uids, vec![2, 3]);
        // Abrir uma adiantada a marca como aberta; adiantar de novo uma
        // aberta não a desmarca.
        let mut prefetched = entry(4, 0, 10);
        prefetched.opened = false;
        index.put(entry(4, 3000, 10), BIG);
        assert!(index.find("INBOX", 7, 4).unwrap().opened);
        index.put(prefetched, BIG);
        assert!(index.find("INBOX", 7, 4).unwrap().opened);
    }

    /// Spec 49, R6: no modo total a ordem vale entre as contas.
    #[test]
    fn total_mode_evicts_across_accounts() {
        let mut a = OfflineIndex::new("a");
        let mut b = OfflineIndex::new("b");
        a.put(entry(1, 100, 60 * MB), BIG);
        a.put(entry(2, 300, 60 * MB), BIG);
        b.put(entry(1, 200, 60 * MB), BIG);
        let mut quota = OfflineQuota {
            mode: QuotaMode::Total,
            total_mb: 100,
            ..Default::default()
        };
        let accounts = [("a", &a), ("b", &b)];
        let out = plan(&quota, &accounts, Some(("a", "INBOX", 7, 1)));
        // A 1 da conta "a" fica (acabou de abrir): saem a "b" 1 e a "a" 2.
        assert_eq!(
            out,
            vec![
                ("b".to_owned(), ("INBOX".to_owned(), 7, 1)),
                ("a".to_owned(), ("INBOX".to_owned(), 7, 2)),
            ]
        );
        // Por conta, cada uma na sua: com 200 MB (padrão) cabe; com 100 MB
        // na "a", sai a lida há mais tempo dela.
        quota.mode = QuotaMode::PerAccount;
        assert!(plan(&quota, &accounts, None).is_empty());
        quota.accounts.insert("a".into(), 100);
        assert_eq!(
            plan(&quota, &accounts, None),
            vec![("a".to_owned(), ("INBOX".to_owned(), 7, 1))]
        );
    }

    /// Spec 49, R4: teto de mensagens por conta, além da cota.
    #[test]
    fn entry_cap_applies_per_account() {
        let mut index = OfflineIndex::new("a");
        for uid in 0..MAX_ENTRIES as u32 {
            index.entries.push(entry(uid, uid as i64 + 10, 1));
        }
        let gone = index.put(entry(99_999, 1, 1), BIG);
        assert_eq!(gone.iter().map(|e| e.uid).collect::<Vec<_>>(), vec![0]);
        assert_eq!(index.entries.len(), MAX_ENTRIES);
        assert!(!prefetch_fits(0, BIG, MAX_ENTRIES, 1));
    }

    /// Spec 49, R10: o adiantamento só tira adiantadas nunca abertas mais
    /// antigas que a candidata; abertas e mais novas ficam, e sem espaço ele
    /// para.
    #[test]
    fn prefetch_stops_without_evicting() {
        assert!(prefetch_fits(90, 100, 5, 10));
        assert!(!prefetch_fits(91, 100, 5, 10));
        assert!(!prefetch_fits(u64::MAX, 100, 5, 1));
        let mut index = OfflineIndex::new("a");
        index.put(entry(1, 50, 40), BIG); // aberta
        for (uid, date) in [(2, 100), (3, 300)] {
            let mut e = entry(uid, 0, 30);
            e.opened = false;
            e.date = date;
            index.put(e, BIG);
        }
        // Cota 100, usado 100: candidata de data 200 só pode tirar a 2.
        assert_eq!(prefetch_room(&index, 0, 100, 200), 30);
        assert_eq!(
            prefetch_make_room(&index, 0, 100, 20, 200),
            Some(vec![("INBOX".to_owned(), 7, 2)])
        );
        assert_eq!(prefetch_make_room(&index, 0, 100, 31, 200), None);
        // Mais antiga que todas: nada a tirar.
        assert_eq!(prefetch_room(&index, 0, 100, 50), 0);
        assert_eq!(prefetch_make_room(&index, 0, 100, 1, 50), None);
        // Com espaço sobrando, nada sai.
        assert_eq!(prefetch_make_room(&index, 0, 200, 50, 50), Some(vec![]));
        // Outras contas (modo total) contam no usado, e o déficit também.
        assert_eq!(prefetch_room(&index, 10, 200, 0), 90);
        assert_eq!(prefetch_room(&index, 20, 100, 200), 10);
    }

    /// Índice da spec 42 (sem `opened` e `date`): todas abertas.
    #[test]
    fn old_index_reads_as_opened() {
        let old: OfflineIndex = serde_json::from_str(
            r#"{"version":1,"account":"a","entries":[{"folder":"INBOX","validity":7,
                "uid":1,"file":"f","size":3,"savedAt":5,"readAt":6}]}"#,
        )
        .unwrap();
        assert!(old.entries[0].opened);
        assert_eq!(old.entries[0].date, 0);
    }

    /// Spec 49, R1–R3 e R15: valores na lista, padrão por conta 200 MB.
    #[test]
    fn quota_snaps_to_choices() {
        let q = OfflineQuota::default();
        assert_eq!(q.mode, QuotaMode::PerAccount);
        assert_eq!(q.limit_for("x"), 200 * MB);
        assert_eq!(snap(0), 100);
        assert_eq!(snap(999), 500);
        assert_eq!(snap(99_999), 10240);
        assert_eq!(total_for(400), 500);
        assert_eq!(total_for(200), 200);
        assert_eq!(total_for(50_000), 10240);
        let q: OfflineQuota = serde_json::from_str(
            r#"{"mode":"total","totalMb":1000,"accounts":{"a":3000,"gone":500}}"#,
        )
        .unwrap();
        assert_eq!(q.limit_for("a"), 500 * MB);
        let q = q.sanitized(&["a"]);
        assert_eq!(q.total_mb, 500);
        assert_eq!(q.accounts.get("a"), Some(&2048));
        assert!(!q.accounts.contains_key("gone"));
        let old: OfflineQuota = serde_json::from_str("{}").unwrap();
        assert_eq!(old, OfflineQuota::default());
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
        index.put(first, BIG);
        index.put(entry(1, 20, 12), BIG);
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
            index.put(entry(uid, uid as i64, 1), BIG);
        }
        let mut other = entry(11, 1, 1);
        other.folder = "Arquivo".into();
        index.put(other, BIG);
        let mut old_gen = entry(15, 1, 1);
        old_gen.validity = 6;
        index.put(old_gen, BIG);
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
