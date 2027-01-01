//! Central local. Uma ação altera somente um registro de uma conta. Nenhum
//! registro concede permissão de rede, envio, leitura ou movimentação.
use crate::{social, Service, ServiceKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Weak};

/// Autorizações efêmeras dos editores. Só o estado do aplicativo mantém
/// referências fortes. Ao suspender e voltar, o novo acesso é outro, mesmo
/// com a mesma identidade. A fila não precisa tomar o lock do aplicativo.
#[derive(Default)]
pub struct MailAccess(HashMap<Scope, Arc<()>>);

#[derive(Clone)]
pub struct MailPermit(Weak<()>);

impl MailPermit {
    pub fn active(&self) -> bool {
        self.0.strong_count() > 0
    }
}

impl MailAccess {
    pub fn grant(&mut self, owner: &Scope) -> MailPermit {
        MailPermit(Arc::downgrade(self.0.entry(owner.clone()).or_default()))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn retain(&mut self, allowed: impl Fn(&Scope) -> bool) {
        self.0
            .retain(|owner, grant| Arc::weak_count(grant) > 0 && allowed(owner));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scope {
    pub id: String,
    pub session: String,
    pub url: String,
    pub mail: Option<(String, String, u16)>,
    pub talk: Option<(String, String, String)>,
    pub whatsapp: bool,
}

impl Scope {
    pub fn of(s: &Service) -> Self {
        Self {
            id: s.id.clone(),
            session: s.session.clone(),
            url: s.url.clone(),
            mail: s
                .mail
                .as_ref()
                .map(|a| (a.user.clone(), a.host.clone(), a.port)),
            talk: s
                .talk
                .as_ref()
                .map(|a| (a.server.clone(), a.user.clone(), a.uid.clone())),
            whatsapp: s.wa_reader(),
        }
    }

    pub fn permits(&self, service: &Service, locked: bool, in_mode: bool) -> bool {
        !locked && in_mode && *self == Self::of(service)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind",
    deny_unknown_fields
)]
pub enum Origin {
    Mail {
        folder: String,
        uid: u32,
        validity: u32,
        message_id: Option<String>,
        peer: Option<String>,
    },
    Whatsapp {
        chat: String,
        message: Option<String>,
    },
    Talk {
        room: String,
        message: Option<u64>,
    },
    Site,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Reply,
    Waiting,
    Snoozed,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind",
    deny_unknown_fields
)]
pub enum Data {
    Follow {
        origin: Origin,
        title: String,
        person: String,
        labels: Vec<String>,
        state: Phase,
        due: Option<u64>,
        created: u64,
    },
    Bookmark {
        title: String,
        url: String,
    },
    Template {
        title: String,
        subject: String,
        body: String,
    },
    Rule {
        field: Field,
        pattern: String,
        label: String,
    },
    Contact {
        group: String,
        name: String,
        address: String,
        labels: Vec<String>,
    },
    Search {
        title: String,
        filters: String,
    },
    Folder {
        path: String,
        title: String,
    },
    Inbox {
        included: bool,
    },
    Workspace {
        title: String,
        panes: Vec<Scope>,
        vertical: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Sender,
    Domain,
    Subject,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    pub key: String,
    pub revision: u64,
    pub data: Data,
}

fn short(v: &str, max: usize) -> bool {
    v.len() <= max && !v.trim().is_empty() && !v.chars().any(char::is_control)
}
fn optional(v: &str, max: usize) -> bool {
    v.is_empty() || short(v, max)
}
fn labels_ok(labels: &[String]) -> bool {
    labels.len() <= 12 && labels.iter().all(|v| short(v, 96))
}
impl Origin {
    pub fn valid(&self, s: &Service) -> bool {
        match self {
            Self::Mail {
                folder,
                uid,
                validity,
                message_id,
                peer,
            } => {
                s.mail.is_some()
                    && short(folder, 4096)
                    && *uid > 0
                    && *validity > 0
                    && message_id.as_deref().is_none_or(|v| short(v, 1024))
                    && peer.as_deref().is_none_or(|v| short(v, 512))
            }
            Self::Whatsapp { chat, message } => {
                s.wa_reader()
                    && short(chat, 128)
                    && message.as_deref().is_none_or(|v| short(v, 256))
            }
            Self::Talk { room, .. } => s.talk.is_some() && short(room, 256),
            Self::Site => true,
        }
    }
}

impl Record {
    pub fn wa_chat(&self) -> Option<&str> {
        match &self.data {
            Data::Follow {
                origin: Origin::Whatsapp { chat, .. },
                ..
            } => Some(chat),
            _ => None,
        }
    }

    fn valid(&self, s: &Service) -> bool {
        if !short(&self.key, 80)
            || !self
                .key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return false;
        }
        match &self.data {
            Data::Follow {
                origin,
                title,
                person,
                labels,
                state,
                due,
                created,
            } => {
                origin.valid(s)
                    && short(title, 1000)
                    && optional(person, 512)
                    && labels_ok(labels)
                    && *created < 8_640_000_000_000_000
                    && due.is_none_or(|v| v < 8_640_000_000_000_000)
                    && (*state != Phase::Snoozed || due.is_some())
            }
            Data::Bookmark { title, url } => {
                s.kind == ServiceKind::Discord
                    && short(title, 160)
                    && social::destination(s, Some(url)).is_some()
            }
            Data::Template {
                title,
                subject,
                body,
            } => {
                s.mail.is_some()
                    && short(title, 160)
                    && optional(subject, 1000)
                    && !body.trim().is_empty()
                    && body.len() <= 32000
                    && !body.contains('\0')
            }
            Data::Rule { pattern, label, .. } => {
                s.mail.is_some() && short(pattern, 320) && short(label, 96)
            }
            Data::Contact {
                group,
                name,
                address,
                labels,
            } => short(group, 80) && short(name, 320) && short(address, 512) && labels_ok(labels),
            Data::Search { title, filters } => {
                s.mail.is_some() && short(title, 160) && short(filters, 4096)
            }
            Data::Folder { path, title } => {
                s.mail.is_some() && short(path, 4096) && short(title, 1024)
            }
            Data::Inbox { .. } => s.mail.is_some() && self.key == "inbox",
            Data::Workspace { title, panes, .. } => {
                short(title, 160)
                    && (2..=3).contains(&panes.len())
                    && panes.first() == Some(&Scope::of(s))
                    && panes.iter().enumerate().all(|(i, pane)| {
                        short(&pane.id, 40)
                            && short(&pane.session, 64)
                            && !panes[..i].iter().any(|other| other.id == pane.id)
                    })
            }
        }
    }
}

/// Chave das pendências criadas pelo lembrete sem resposta (spec 65). É a
/// única diferença para uma feita à mão: o formato do quadro não muda, e uma
/// versão antiga do Papeo continua lendo.
const REMINDER: &str = "auto-";

/// Lembrete ainda à espera de resposta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub key: String,
    pub sent: crate::mailbox::SentRef,
    pub due: Option<u64>,
}

/// Texto de fora num campo da pendência: uma linha, no tamanho aceito.
fn line(text: &str, max: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut end = clean.len().min(max);
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    clean[..end].trim().to_owned()
}

/// Pendência "Aguardando retorno" de um e-mail enviado. Sem a cópia em
/// Enviados (`sent`), fica ligada só à conta. Datas em milissegundos.
pub fn reminder(
    id: &str,
    sent: Option<crate::mailbox::SentRef>,
    subject: &str,
    person: &str,
    peer: &str,
    created: u64,
    due: u64,
) -> Record {
    let title = line(subject, 1000);
    let peer = line(peer, 512);
    Record {
        key: format!("{REMINDER}{id}"),
        revision: 0,
        data: Data::Follow {
            origin: match sent {
                Some(s) => Origin::Mail {
                    folder: s.folder,
                    uid: s.uid,
                    validity: s.validity,
                    message_id: Some(s.message_id),
                    peer: (!peer.is_empty()).then_some(peer),
                },
                None => Origin::Site,
            },
            title: if title.is_empty() {
                crate::i18n::tr("(sem assunto)").to_owned()
            } else {
                title
            },
            person: line(person, 512),
            labels: Vec::new(),
            state: Phase::Waiting,
            due: Some(due),
            created,
        },
    }
}

/// Busca salva: a pasta vai nos filtros como `"folder": "/caminho"`.
fn follow_search(filters: &str, renamed: &crate::mailbox::Renamed) -> Option<String> {
    let mut json: serde_json::Value = serde_json::from_str(filters).ok()?;
    let folder = json.get_mut("folder")?;
    let new = renamed.apply(folder.as_str()?.strip_prefix('/')?)?;
    *folder = format!("/{new}").into();
    Some(json.to_string())
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(Clone))]
#[serde(deny_unknown_fields)]
pub struct Board {
    version: u8,
    pub owner: Scope,
    revision: u64,
    records: Vec<Record>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    Changed,
    Invalid,
    Full,
    Hidden,
}

impl Board {
    pub fn new(owner: Scope) -> Self {
        Self {
            version: 1,
            owner,
            revision: 0,
            records: Vec::new(),
        }
    }
    pub fn current(&self) -> bool {
        self.version == 1
    }
    /// Consome o quadro já decifrado. A consulta de prazos também usa este
    /// caminho, por isso não duplicamos o conteúdo de todas as pendências.
    pub fn into_visible(
        mut self,
        allowed: impl Fn(&Record) -> bool,
        mut can_open: impl FnMut(&Scope) -> bool,
    ) -> Vec<Record> {
        // A primeira fase pode consultar o armazenamento de conversas. Termina
        // antes de can_open obter a visão das contas sob o lock do aplicativo.
        self.records.retain(allowed);
        for row in &mut self.records {
            // A conta dona ainda pode descartar a divisão antiga. Endereços,
            // sessões e logins de painéis indisponíveis não chegam à janela.
            if let Data::Workspace { panes, .. } = &mut row.data {
                if !panes.iter().all(&mut can_open) {
                    panes.clear();
                }
            }
        }
        self.records
    }

    /// Pasta de e-mail renomeada (spec 73, R3): pendências e favoritas
    /// seguem o nome novo. `true`: algo mudou.
    pub fn follow_folder(&mut self, renamed: &crate::mailbox::Renamed) -> bool {
        let mut changed = false;
        for row in &mut self.records {
            let path = match &mut row.data {
                Data::Follow {
                    origin: Origin::Mail { folder, .. },
                    ..
                } => folder,
                Data::Folder { path, .. } => path,
                Data::Search { filters, .. } => {
                    if let Some(new) = follow_search(filters, renamed) {
                        *filters = new;
                        self.revision += 1;
                        row.revision = self.revision;
                        changed = true;
                    }
                    continue;
                }
                _ => continue,
            };
            let Some(new) = renamed.apply(path).filter(|new| new != path) else {
                continue;
            };
            *path = new;
            self.revision += 1;
            row.revision = self.revision;
            changed = true;
        }
        changed
    }

    /// Lembretes em que uma resposta ainda interessa: os que a pessoa não
    /// tirou de "Aguardando retorno" e que têm a mensagem enviada.
    pub fn reminders(&self) -> Vec<Reminder> {
        self.records
            .iter()
            .filter(|r| r.key.starts_with(REMINDER))
            .filter_map(|r| match &r.data {
                Data::Follow {
                    origin:
                        Origin::Mail {
                            folder,
                            uid,
                            validity,
                            message_id: Some(message_id),
                            ..
                        },
                    state: Phase::Waiting,
                    due,
                    ..
                } => Some(Reminder {
                    key: r.key.clone(),
                    sent: crate::mailbox::SentRef {
                        folder: folder.clone(),
                        uid: *uid,
                        validity: *validity,
                        message_id: message_id.clone(),
                    },
                    due: *due,
                }),
                _ => None,
            })
            .collect()
    }

    /// Conclui o lembrete respondido, se ele ainda espera (a pessoa pode ter
    /// mexido nele durante a procura). `true`: mudou.
    pub fn answered(&mut self, s: &Service, key: &str) -> Result<bool, Conflict> {
        if !self.reminders().iter().any(|r| r.key == key) {
            return Ok(false);
        }
        let Some(mut item) = self.records.iter().find(|r| r.key == key).cloned() else {
            return Ok(false);
        };
        if let Data::Follow { state, .. } = &mut item.data {
            *state = Phase::Done;
        }
        let at = self.records.iter().position(|r| r.key == key);
        self.change(s, item, false, |_| true)?;
        // Continua sendo do lembrete: só a pessoa o solta (ver `change`).
        if let Some(row) = at.and_then(|i| self.records.get_mut(i)) {
            row.key = key.to_owned();
        }
        Ok(true)
    }

    pub fn change(
        &mut self,
        s: &Service,
        mut item: Record,
        remove: bool,
        allowed: impl Fn(&Record) -> bool,
    ) -> Result<(), Conflict> {
        if self.owner != Scope::of(s) || !self.current() {
            return Err(Conflict::Changed);
        }
        if !allowed(&item) {
            return Err(Conflict::Hidden);
        }
        if !remove && !item.valid(s) {
            return Err(Conflict::Invalid);
        }
        let pos = self.records.iter().position(|r| r.key == item.key);
        if let Some(i) = pos {
            let current = &self.records[i];
            if !allowed(current) {
                return Err(Conflict::Hidden);
            }
            if current.revision != item.revision
                || std::mem::discriminant(&current.data) != std::mem::discriminant(&item.data)
            {
                return Err(Conflict::Changed);
            }
            if let (Data::Follow { origin: a, .. }, Data::Follow { origin: b, .. }) =
                (&current.data, &item.data)
            {
                if a != b {
                    return Err(Conflict::Changed);
                }
            }
        } else if item.revision != 0 || remove {
            return Err(Conflict::Changed);
        } else if self.records.len() >= 2000 {
            return Err(Conflict::Full);
        }
        // A pessoa mudou o estado do lembrete: ele vira uma pendência comum,
        // e a procura da resposta não mexe mais nele (spec 65, R7), nem se
        // ele voltar a aguardar.
        if let (
            Some(Data::Follow { state: before, .. }),
            Data::Follow { state: after, .. },
            Some(plain),
        ) = (
            pos.map(|i| &self.records[i].data),
            &item.data,
            item.key.strip_prefix(REMINDER),
        ) {
            if before != after && !self.records.iter().any(|r| r.key == plain) {
                item.key = plain.to_owned();
            }
        }
        self.revision = self.revision.checked_add(1).ok_or(Conflict::Full)?;
        item.revision = self.revision;
        match pos {
            Some(i) if remove => {
                self.records.remove(i);
            }
            Some(i) => self.records[i] = item,
            None => self.records.push(item),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn follow() -> Record {
        Record {
            key: "one".into(),
            revision: 0,
            data: Data::Follow {
                origin: Origin::Site,
                title: "Voltar".into(),
                person: String::new(),
                labels: vec![],
                state: Phase::Reply,
                due: None,
                created: 1,
            },
        }
    }
    #[test]
    fn pending_access_is_revoked_even_after_returning_to_the_same_mode() {
        let mut access = MailAccess::default();
        let a = Scope::of(&Service::new(ServiceKind::Gmail, None, None).unwrap());
        let b = Scope::of(&Service::new(ServiceKind::Gmail, None, None).unwrap());
        let waiting = access.grant(&a);
        let cloned = waiting.clone();
        let other = access.grant(&b);
        access.retain(|owner| owner != &a);
        let new = access.grant(&a);
        assert!(new.active() && other.active());
        assert!(!waiting.active() && !cloned.active());
        access.retain(|_| false);
        assert!(!new.active() && !other.active());
        assert!(access.grant(&a).active());
        assert!(!waiting.active());
    }

    #[test]
    fn reminder_closes_only_while_it_waits() {
        let s: Service = serde_json::from_value(serde_json::json!({
            "id": "svc-1", "kind": "gmail", "name": "Conta", "url": "https://mail.google.com/", "session": "",
            "mail": {"host": "imap.x.com", "port": 993, "user": "eu@x.com"}
        }))
        .unwrap();
        let sent = crate::mailbox::SentRef {
            folder: "Sent".into(),
            uid: 2,
            validity: 7,
            message_id: "<meu@x.com>".into(),
        };
        let mut board = Board::new(Scope::of(&s));
        let row = |id: &str, sent| reminder(id, sent, "Pro\nposta", "Ana", "ana@y.com", 5, 9);
        board
            .change(&s, row("a1", Some(sent.clone())), false, |_| true)
            .unwrap();
        // Sem a cópia em Enviados, e feita à mão: não são acompanhadas.
        board.change(&s, row("a2", None), false, |_| true).unwrap();
        let mut manual = row("a3", Some(sent.clone()));
        manual.key = "manual".into();
        board.change(&s, manual, false, |_| true).unwrap();
        assert_eq!(
            board.reminders(),
            [Reminder {
                key: "auto-a1".into(),
                sent,
                due: Some(9)
            }]
        );
        assert!(!board.answered(&s, "auto-a2").unwrap());
        assert!(!board.answered(&s, "manual").unwrap());
        assert!(board.answered(&s, "auto-a1").unwrap());
        assert!(!board.answered(&s, "auto-a1").unwrap());
        assert!(board.reminders().is_empty());
        assert!(board.records.iter().any(|r| matches!(&r.data,
            Data::Follow { title, state: Phase::Done, .. } if title == "Pro posta")));
        // A pessoa reabre a pendência concluída: a resposta antiga não a
        // conclui de novo.
        let mut again = board
            .records
            .iter()
            .find(|r| r.key == "auto-a1")
            .cloned()
            .unwrap();
        if let Data::Follow { state, .. } = &mut again.data {
            *state = Phase::Waiting;
        }
        board.change(&s, again, false, |_| true).unwrap();
        assert!(board.reminders().is_empty());
        assert!(!board.answered(&s, "auto-a1").unwrap() && !board.answered(&s, "a1").unwrap());
        assert_eq!(board.records.iter().filter(|r| r.key == "a1").count(), 1);
        // Sem assunto, ou assunto longo com acento no corte: continua válida.
        for subject in ["", &"é".repeat(900)] {
            assert!(reminder("b", None, subject, "", "", 1, 2).valid(&s));
        }
    }

    #[test]
    fn scope_revision_and_lock() {
        let mut s = Service::new(ServiceKind::Discord, None, None).unwrap();
        let owner = Scope::of(&s);
        assert!(owner.permits(&s, false, true));
        assert!(!owner.permits(&s, true, true));
        assert!(!owner.permits(&s, false, false));
        let mut board = Board::new(owner.clone());
        board.change(&s, follow(), false, |_| true).unwrap();
        assert_eq!(
            board.change(&s, follow(), false, |_| true),
            Err(Conflict::Changed)
        );
        let mut row = board.clone().into_visible(|_| true, |_| true).remove(0);
        assert_eq!(
            board.change(&s, row.clone(), true, |_| false),
            Err(Conflict::Hidden)
        );
        if let Data::Follow { state, .. } = &mut row.data {
            *state = Phase::Snoozed;
        }
        assert_eq!(
            board.change(&s, row.clone(), false, |_| true),
            Err(Conflict::Invalid)
        );
        let raw = serde_json::to_vec(&board).unwrap();
        let mut board: Board = serde_json::from_slice(&raw).unwrap();
        s.session.push('1');
        assert!(!owner.permits(&s, false, true));
        assert_eq!(
            board.change(&s, row.clone(), true, |_| true),
            Err(Conflict::Changed)
        );
        s.session.pop();
        board.change(&s, row.clone(), true, |_| true).unwrap();
        assert_eq!(
            board.change(&s, row, true, |_| true),
            Err(Conflict::Changed)
        );
        assert!(board.into_visible(|_| true, |_| true).is_empty());
    }
    #[test]
    fn workspace_belongs_to_first_account_and_never_repeats_a_pane() {
        let first = Service::new(ServiceKind::Discord, None, None).unwrap();
        let other = Service::new(ServiceKind::Telegram, None, None).unwrap();
        let a = Scope::of(&first);
        let b = Scope::of(&other);
        let valid = |panes| {
            Record {
                data: Data::Workspace {
                    title: "Atendimento".into(),
                    panes,
                    vertical: false,
                },
                ..follow()
            }
            .valid(&first)
        };
        assert!(valid(vec![a.clone(), b.clone()]));
        assert!(!valid(vec![b.clone(), a.clone()]));
        assert!(!valid(vec![a.clone(), b.clone(), a.clone()]));
        let mut changed = a;
        changed.url = "https://example.org/".into();
        assert!(!valid(vec![changed, b]));
    }

    #[test]
    fn unavailable_workspace_hides_pane_identities_but_can_be_removed() {
        let first = Service::new(ServiceKind::Discord, None, None).unwrap();
        let other = Service::new(ServiceKind::Telegram, None, None).unwrap();
        let mut board = Board::new(Scope::of(&first));
        let mut workspace = follow();
        workspace.data = Data::Workspace {
            title: "teste".into(),
            panes: vec![Scope::of(&first), Scope::of(&other)],
            vertical: true,
        };
        board.change(&first, workspace, false, |_| true).unwrap();
        let redacted = board
            .clone()
            .into_visible(|_| true, |p| p.id != other.id)
            .remove(0);
        assert!(matches!(&redacted.data, Data::Workspace { panes, .. } if panes.is_empty()));
        assert!(!serde_json::to_string(&redacted)
            .unwrap()
            .contains(&other.session));
        let full = board.clone().into_visible(|_| true, |_| true);
        assert!(matches!(&full[0].data, Data::Workspace { panes, .. } if panes.len() == 2));
        assert_eq!(
            board.change(&first, redacted.clone(), false, |_| true),
            Err(Conflict::Invalid)
        );
        board.change(&first, redacted, true, |_| true).unwrap();
        assert!(board.into_visible(|_| true, |_| true).is_empty());
    }

    #[test]
    fn cannot_plant_bookmark_or_cross_account_reference() {
        let s = Service::new(ServiceKind::Telegram, None, None).unwrap();
        let mut board = Board::new(Scope::of(&s));
        let mut item = follow();
        item.data = Data::Bookmark {
            title: "x".into(),
            url: "https://discord.com/channels/1/2".into(),
        };
        assert_eq!(
            board.change(&s, item, false, |_| true),
            Err(Conflict::Invalid)
        );
        let mut item = follow();
        if let Data::Follow { origin, .. } = &mut item.data {
            *origin = Origin::Whatsapp {
                chat: "x".into(),
                message: None,
            };
        }
        assert_eq!(
            board.change(&s, item, false, |_| true),
            Err(Conflict::Invalid)
        );
    }

    #[test]
    fn the_board_follows_a_renamed_folder() {
        let renamed = crate::mailbox::Renamed {
            from: "Avisos".into(),
            to: "Banco".into(),
            delimiter: Some('/'),
        };
        let filters = |folder: &str| format!(r#"{{"folder":"{folder}","text":"a"}}"#);
        assert_eq!(
            follow_search(&filters("/Avisos/2026"), &renamed),
            Some(filters("/Banco/2026"))
        );
        // Papel (`inbox`), outra pasta ou texto que não é JSON: nada muda.
        assert_eq!(follow_search(&filters("Avisos"), &renamed), None);
        assert_eq!(follow_search(&filters("/Outra"), &renamed), None);
        assert_eq!(follow_search("x", &renamed), None);

        let mut row = follow();
        if let Data::Follow { origin, .. } = &mut row.data {
            *origin = Origin::Mail {
                folder: "Avisos".into(),
                uid: 7,
                validity: 1,
                message_id: None,
                peer: None,
            };
        }
        let mut board = Board::new(Scope {
            id: "a".into(),
            session: "a".into(),
            url: String::new(),
            mail: None,
            talk: None,
            whatsapp: false,
        });
        board.records.push(row);
        let before = board.revision;
        assert!(board.follow_folder(&renamed));
        assert!(board.revision > before);
        assert_eq!(board.records[0].revision, board.revision);
        assert!(matches!(&board.records[0].data,
            Data::Follow { origin: Origin::Mail { folder, .. }, .. } if folder == "Banco"));
        assert!(!board.follow_folder(&renamed));
    }
}
