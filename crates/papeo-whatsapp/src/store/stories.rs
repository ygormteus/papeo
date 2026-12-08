//! Status (spec 52, R60–R62): os dos contatos e os meus, só das últimas
//! 24 horas, em `status.json` (até 500). A agenda sincronizada pelo celular
//! (R61) fica em `chats.json` (`contacts`).

use super::*;

pub const STATUS_FILE: &str = "status.json";
/// Endereço dos status no protocolo.
pub const STATUS_JID: &str = "status@broadcast";
const STATUS_MAX: usize = 500;
/// Status vale 24 horas.
pub const STATUS_TTL: i64 = 24 * 3600;
/// Quem viu cada status meu (no máximo).
const VIEWERS_MAX: usize = 5000;
/// Contatos da agenda guardados (no máximo).
pub const CONTACTS_MAX: usize = 10_000;
/// Cópia inteira da agenda terminada: segundos sem contato novo dela.
pub const CONTACTS_SETTLE: i64 = 10;

/// Agora, em segundos Unix.
pub(super) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Um status guardado: a mensagem e o que é só de status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Story {
    #[serde(flatten)]
    pub msg: Msg,
    /// Quem postou (vazio = eu).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// Fundo do status de texto (`0xAARRGGBB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<u32>,
    /// Dos outros: já vi.
    #[serde(default, skip_serializing_if = "is_false")]
    pub seen: bool,
    /// Meus publicados pelo Papeo: para quem foi (LID), para apagar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recipients: Vec<String>,
    /// Meus: quem viu.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub viewers: Vec<Viewer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Viewer {
    pub jid: String,
    pub at: i64,
}

impl Story {
    /// Cópia para a tela: sem a mensagem codificada e sem os destinatários.
    pub fn for_ui(&self) -> Story {
        Story {
            msg: self.msg.for_ui(),
            recipients: Vec::new(),
            ..self.clone()
        }
    }

    /// Meu e publicado pelo Papeo: dá para apagar (R62).
    pub fn deletable(&self) -> bool {
        self.msg.from_me && !self.recipients.is_empty()
    }
}

/// Contato com status, para a tela (R60).
#[derive(Debug, Clone, PartialEq)]
pub struct StoryAuthor {
    pub jid: String,
    pub name: Option<String>,
    pub phone: Option<String>,
    /// Do mais antigo ao mais novo, prontos para a tela.
    pub items: Vec<Story>,
    pub unseen: usize,
    pub last: i64,
}

/// Contato da agenda do celular (R61).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Lê `status.json` (ilegível = vazio: os status voltam a chegar), sem os
/// passados de 24 horas.
pub(super) fn load(dir: &Path) -> Vec<Story> {
    let now = unix_now();
    let mut list: Vec<Story> = std::fs::read(dir.join(STATUS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Story>>(&b).ok())
        .unwrap_or_default();
    list.retain(|s| s.msg.ts > now - STATUS_TTL);
    list.sort_by_key(|s| s.msg.ts);
    list
}

impl Store {
    /// Há status passados de 24 horas ou uma cópia da agenda a fechar (o
    /// thread da sessão grava, e a gravação poda).
    pub(super) fn stories_due(&self) -> bool {
        self.contacts_sync.is_some()
            || self
                .stories
                .first()
                .is_some_and(|s| s.msg.ts <= unix_now() - STATUS_TTL)
    }

    /// Antes de gravar: poda os status e fecha a cópia da agenda.
    pub(super) fn settle_stories(&mut self) {
        let now = unix_now();
        self.prune_stories(now);
        self.settle_contacts(now);
    }

    /// Aprendeu o número de um LID: o autor dos status passa ao número (é
    /// por ele que as conversas, trancadas inclusive, são achadas).
    pub(super) fn rekey_stories(&mut self, lid: &str, pn: &str) {
        for s in &mut self.stories {
            if s.author == lid {
                s.author = pn.to_owned();
                self.stories_dirty = true;
            }
        }
    }

    /// Tira os passados de 24 horas e o excesso (os mais velhos).
    fn prune_stories(&mut self, now: i64) {
        let before = self.stories.len();
        self.stories.retain(|s| s.msg.ts > now - STATUS_TTL);
        self.stories.sort_by_key(|s| s.msg.ts);
        let excess = self.stories.len().saturating_sub(STATUS_MAX);
        self.stories.drain(..excess);
        if self.stories.len() != before {
            self.stories_dirty = true;
        }
    }

    /// Status que chegou (R60): novo, meu publicado pelo celular, ou o
    /// autor apagando um. `true` se a lista mudou.
    pub fn add_status(&mut self, inc: &Incoming, now: i64) -> bool {
        let author = if inc.from_me {
            String::new()
        } else {
            let alt = inc.sender_alt.as_deref();
            self.canonical(&inc.sender, alt)
        };
        match &inc.parsed {
            Parsed::Revoke { target } => {
                // O autor pode ter sido guardado pelo LID antes de o número
                // ser conhecido.
                let who = self.resolve(&author);
                let before = self.stories.len();
                let mine = |s: &Story| s.author == author || self.resolve(&s.author) == who;
                let keep: Vec<bool> = self
                    .stories
                    .iter()
                    .map(|s| !(s.msg.id == *target && mine(s)))
                    .collect();
                let mut keep = keep.into_iter();
                self.stories.retain(|_| keep.next().unwrap_or(true));
                let changed = self.stories.len() != before;
                self.stories_dirty |= changed;
                changed
            }
            Parsed::Body(body) => {
                if inc.ts <= now - STATUS_TTL
                    || body.view_once
                    || self.stories.iter().any(|s| s.msg.id == inc.id)
                {
                    return false;
                }
                let mut msg = self.msg_of(inc, body);
                msg.sender = String::new();
                msg.sender_name = None;
                self.stories.push(Story {
                    msg,
                    author,
                    background: body.background,
                    ..Story::default()
                });
                self.stories_dirty = true;
                self.prune_stories(now);
                true
            }
            _ => false,
        }
    }

    /// Meu status publicado pelo Papeo (R61).
    pub fn add_my_status(&mut self, story: Story, now: i64) {
        self.stories.retain(|s| s.msg.id != story.msg.id);
        self.stories.push(story);
        self.stories_dirty = true;
        self.prune_stories(now);
    }

    /// Os status para a tela (R60, R62): os dos outros por contato (não
    /// vistos primeiro, depois o mais recente) e os meus.
    pub fn statuses(&mut self, now: i64) -> (Vec<StoryAuthor>, Vec<Story>) {
        self.prune_stories(now);
        let mut authors: Vec<StoryAuthor> = Vec::new();
        let mut mine = Vec::new();
        for s in &self.stories {
            if s.msg.from_me {
                mine.push(s.for_ui());
                continue;
            }
            let item = s.for_ui();
            match authors.iter_mut().find(|a| a.jid == s.author) {
                Some(a) => {
                    a.unseen += usize::from(!s.seen);
                    a.last = a.last.max(s.msg.ts);
                    a.items.push(item);
                }
                None => authors.push(StoryAuthor {
                    jid: s.author.clone(),
                    name: self.person_name(&s.author),
                    phone: phone_of(&s.author),
                    unseen: usize::from(!s.seen),
                    last: s.msg.ts,
                    items: vec![item],
                }),
            }
        }
        authors.sort_by(|a, b| {
            (b.unseen > 0)
                .cmp(&(a.unseen > 0))
                .then(b.last.cmp(&a.last))
        });
        (authors, mine)
    }

    /// Vi o status `id` de `author`: `true` se ainda não tinha visto.
    pub fn status_seen(&mut self, author: &str, id: &str) -> bool {
        // A tela pode ter o autor pelo LID e o guarda já pelo número.
        let who = self.resolve(author);
        let at = self.stories.iter().position(|s| {
            !s.msg.from_me
                && s.msg.id == id
                && (s.author == author || self.resolve(&s.author) == who)
        });
        match at.map(|i| &mut self.stories[i]) {
            Some(s) if !s.seen => {
                s.seen = true;
                self.stories_dirty = true;
                true
            }
            _ => false,
        }
    }

    /// Alguém viu um status meu (R62); `true` se é novidade.
    pub fn status_viewed(&mut self, id: &str, who: &str, at: i64) -> bool {
        let who = self.resolve(who);
        let Some(s) = self
            .stories
            .iter_mut()
            .find(|s| s.msg.from_me && s.msg.id == id)
        else {
            return false;
        };
        if s.viewers.len() >= VIEWERS_MAX || s.viewers.iter().any(|v| v.jid == who) {
            return false;
        }
        s.viewers.push(Viewer { jid: who, at });
        self.stories_dirty = true;
        true
    }

    /// O status guardado (com a mensagem codificada, para a mídia).
    pub fn status(&self, id: &str) -> Option<&Story> {
        self.stories.iter().find(|s| s.msg.id == id)
    }

    /// Tira um status meu (apagado, R62).
    pub fn remove_my_status(&mut self, id: &str) -> bool {
        let before = self.stories.len();
        self.stories.retain(|s| !(s.msg.from_me && s.msg.id == id));
        let changed = self.stories.len() != before;
        self.stories_dirty |= changed;
        changed
    }

    /// Contato da agenda chegou ou mudou (R61); aprende o par LID/número.
    /// `full`: veio numa cópia inteira da agenda; quem não vier nela sai
    /// (`settle_contacts`).
    pub fn set_contact(&mut self, jid: &str, contact: Contact, full: bool, now: i64) {
        if let (Some(lid), Some(pn)) = (contact.lid.as_deref(), contact.pn.as_deref()) {
            self.learn(lid, pn);
        }
        if full {
            let sync = self
                .contacts_sync
                .get_or_insert_with(|| (now, HashSet::new()));
            sync.0 = now;
            sync.1.insert(jid.to_owned());
        }
        if self.contacts.get(jid) == Some(&contact) {
            return;
        }
        if !self.contacts.contains_key(jid) && self.contacts.len() >= CONTACTS_MAX {
            return;
        }
        self.contacts.insert(jid.to_owned(), contact);
        self.index_dirty = true;
    }

    /// Contato saiu da agenda: sai por qualquer endereço da pessoa (o
    /// contato pode ter sido guardado pelo número e sair pelo LID).
    pub fn remove_contact(&mut self, jid: &str) {
        let gone = self.addresses_of(jid);
        let before = self.contacts.len();
        self.contacts.retain(|key, c| {
            !(gone.contains(key)
                || c.pn.as_ref().is_some_and(|a| gone.contains(a))
                || c.lid.as_ref().is_some_and(|a| gone.contains(a)))
        });
        if self.contacts.len() != before {
            self.index_dirty = true;
        }
    }

    /// Fecha a cópia inteira da agenda depois de `CONTACTS_SETTLE` sem
    /// contato novo dela: quem não veio saiu (apagado no celular com o
    /// Papeo desligado). Uma cópia interrompida só tira gente (nunca põe).
    ///
    /// Não há sinal de fim da cópia: se ela trouxe menos da metade da agenda
    /// guardada, foi cortada no meio (ou é só uma parte) e não tira ninguém.
    pub fn settle_contacts(&mut self, now: i64) {
        let Some((at, seen)) = &self.contacts_sync else {
            return;
        };
        if now - at < CONTACTS_SETTLE {
            return;
        }
        if seen.len() * 2 >= self.contacts.len() {
            let before = self.contacts.len();
            self.contacts.retain(|key, _| seen.contains(key));
            if self.contacts.len() != before {
                self.index_dirty = true;
            }
        }
        self.contacts_sync = None;
    }

    /// A conexão caiu: a cópia da agenda em andamento ficou pela metade e
    /// não tira ninguém.
    pub fn abort_contacts_sync(&mut self) {
        self.contacts_sync = None;
    }

    /// A pessoa tem conversa trancada por qualquer endereço (R28, R60).
    pub fn person_locked(&self, jid: &str) -> bool {
        self.addresses_of(jid).iter().any(|a| self.is_locked(a))
    }

    /// A agenda já chegou do celular.
    pub fn has_contacts(&self) -> bool {
        !self.contacts.is_empty()
    }

    /// Endereços de cada contato da agenda (número e LID, quando há, e o
    /// par aprendido).
    pub fn contact_addresses(&self) -> Vec<Vec<String>> {
        // O inverso do mapa uma vez só (a agenda e o mapa têm milhares).
        let mut lids_of: HashMap<&str, Vec<&str>> = HashMap::new();
        for (lid, pn) in &self.lid_pn {
            lids_of.entry(pn.as_str()).or_default().push(lid.as_str());
        }
        self.contacts
            .iter()
            .map(|(jid, c)| {
                let mut all: Vec<String> = Vec::new();
                let mut add = |a: &str| {
                    if !all.iter().any(|x| x == a) {
                        all.push(a.to_owned());
                    }
                };
                for x in std::iter::once(jid).chain([&c.pn, &c.lid].into_iter().flatten()) {
                    add(x);
                    if let Some(pn) = self.lid_pn.get(x) {
                        add(pn);
                    }
                    for lid in lids_of.get(x.as_str()).into_iter().flatten() {
                        add(lid);
                    }
                }
                all
            })
            .collect()
    }

    /// Nome de uma pessoa para a tela de status: o da conversa, o da agenda
    /// ou o de exibição.
    pub fn person_name(&self, jid: &str) -> Option<String> {
        let pn = self.lid_pn.get(jid).map_or(jid, String::as_str);
        self.chats
            .get(pn)
            .and_then(|c| c.name.clone())
            .or_else(|| {
                self.contacts
                    .get(pn)
                    .or_else(|| self.contacts.get(jid))
                    .and_then(|c| c.name.clone())
            })
            .or_else(|| self.name_of(jid))
    }

    /// O endereço e o par LID/número aprendido (R61).
    pub fn addresses_of(&self, jid: &str) -> Vec<String> {
        let mut all = vec![jid.to_owned()];
        if let Some(pn) = self.lid_pn.get(jid) {
            all.push(pn.clone());
        }
        for (lid, pn) in &self.lid_pn {
            if pn == jid && !all.contains(lid) {
                all.push(lid.clone());
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Body;

    const ANA: &str = "5511999990001@s.whatsapp.net";
    const ANA_LID: &str = "111111111111111@lid";
    const LEO: &str = "5511999990002@s.whatsapp.net";

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "papeo-wa-stories-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn status(sender: &str, alt: Option<&str>, id: &str, ts: i64, parsed: Parsed) -> Incoming {
        Incoming {
            id: id.into(),
            chat: STATUS_JID.into(),
            chat_alt: None,
            sender: sender.into(),
            sender_alt: alt.map(str::to_owned),
            push_name: "Ana".into(),
            from_me: false,
            is_group: false,
            ts,
            parsed,
            media: None,
            votes: Vec::new(),
        }
    }

    fn text(t: &str) -> Parsed {
        Parsed::Body(Body {
            text: t.into(),
            background: Some(0xFF1E_6E4F),
            ..Body::default()
        })
    }

    #[test]
    fn statuses_expire_revoke_and_persist() {
        let dir = tmp();
        let now = unix_now();
        let mut s = Store::open(&dir);
        // Pelo LID com o número junto: fica no número.
        assert!(s.add_status(&status(ANA_LID, Some(ANA), "a1", now - 10, text("oi")), now));
        assert!(
            !s.add_status(&status(ANA, None, "a1", now - 10, text("oi")), now),
            "repetido"
        );
        assert!(
            !s.add_status(&status(ANA, None, "old", now - STATUS_TTL, text("x")), now),
            "passou de 24 h"
        );
        assert!(s.add_status(&status(LEO, None, "l1", now - 5, text("eu")), now));
        // Só o autor apaga o próprio status.
        let revoke = || Parsed::Revoke {
            target: "a1".into(),
        };
        assert!(!s.add_status(&status(LEO, None, "r", now, revoke()), now));
        assert!(s.add_status(&status(ANA_LID, None, "r", now, revoke()), now));
        assert!(s.status("a1").is_none());
        assert!(s.add_status(&status(ANA, None, "a2", now - 1, text("de novo")), now));

        // Não vistos primeiro; depois de ver, por último.
        assert!(s.status_seen(LEO, "l1"));
        assert!(!s.status_seen(LEO, "l1"), "uma vez");
        let (authors, mine) = s.statuses(now);
        assert!(mine.is_empty());
        assert_eq!(authors[0].jid, ANA);
        assert_eq!(authors[0].unseen, 1);
        assert_eq!(authors[1].jid, LEO);
        assert_eq!(authors[1].unseen, 0);
        assert_eq!(authors[0].items[0].background, Some(0xFF1E_6E4F));

        // Meu status: quem viu (pelo LID, guardado no número), sem repetir.
        let mut msg = Msg {
            id: "m1".into(),
            ts: now - 3,
            text: "meu".into(),
            from_me: true,
            ..Msg::default()
        };
        msg.media = Some("codificada".into());
        s.add_my_status(
            Story {
                msg,
                seen: true,
                recipients: vec![ANA_LID.into()],
                ..Story::default()
            },
            now,
        );
        assert!(s.status_viewed("m1", ANA_LID, now));
        assert!(!s.status_viewed("m1", ANA, now), "a mesma pessoa");
        assert!(!s.status_viewed("a2", LEO, now), "não é meu");
        let (_, mine) = s.statuses(now);
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].viewers[0].jid, ANA);
        assert!(
            mine[0].msg.media.is_none() && mine[0].recipients.is_empty(),
            "só o que a tela usa"
        );
        assert!(s.status("m1").unwrap().deletable());
        s.flush().unwrap();

        // Volta do disco; passadas 24 h, some.
        let mut back = Store::open(&dir);
        assert!(back
            .status("m1")
            .is_some_and(|m| m.recipients == vec![ANA_LID.to_owned()]));
        let (authors, mine) = back.statuses(now + STATUS_TTL);
        assert!(authors.is_empty() && mine.is_empty());
        assert!(!back.remove_my_status("m1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contacts_addresses_and_names() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        assert!(!s.has_contacts());
        s.set_contact(
            ANA,
            Contact {
                pn: Some(ANA.into()),
                lid: Some(ANA_LID.into()),
                name: Some("Ana Agenda".into()),
            },
            false,
            0,
        );
        s.set_contact(
            LEO,
            Contact {
                name: Some("Leo".into()),
                ..Contact::default()
            },
            false,
            0,
        );
        assert!(s.has_contacts());
        let mut all = s.contact_addresses();
        all.sort();
        assert_eq!(
            all,
            vec![
                vec![ANA.to_owned(), ANA_LID.to_owned()],
                vec![LEO.to_owned()]
            ]
        );
        // O LID aprendido pela agenda vale para os dois lados.
        assert_eq!(
            s.addresses_of(ANA_LID),
            vec![ANA_LID.to_owned(), ANA.to_owned()]
        );
        assert_eq!(
            s.addresses_of(ANA),
            vec![ANA.to_owned(), ANA_LID.to_owned()]
        );
        assert_eq!(s.person_name(ANA_LID).as_deref(), Some("Ana Agenda"));
        s.remove_contact(LEO);
        assert_eq!(s.contact_addresses().len(), 1);
        s.flush().unwrap();
        assert!(Store::open(&dir).has_contacts());

        // Saiu pelo LID o contato guardado pelo número.
        s.remove_contact(ANA_LID);
        assert!(!s.has_contacts());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn full_copy_of_contacts_drops_the_missing() {
        let mut s = Store::empty(&tmp());
        let c = |name: &str| Contact {
            name: Some(name.into()),
            ..Contact::default()
        };
        s.set_contact(ANA, c("Ana"), false, 0);
        s.set_contact(LEO, c("Leo"), false, 0);
        // Cópia inteira só com a Ana: o Leo sai depois do prazo.
        s.set_contact(ANA, c("Ana"), true, 100);
        assert!(s.stories_due());
        s.settle_contacts(100 + CONTACTS_SETTLE - 1);
        assert_eq!(s.contact_addresses().len(), 2, "ainda chegando");
        s.settle_contacts(100 + CONTACTS_SETTLE);
        assert_eq!(s.contact_addresses(), vec![vec![ANA.to_owned()]]);
        assert!(!s.stories_due());

        // Cópia com menos da metade (cortada): não tira ninguém.
        for (i, who) in ["1", "2", "3", "4"].iter().enumerate() {
            let jid = format!("551100000000{who}@s.whatsapp.net");
            s.set_contact(&jid, c(who), false, i as i64);
        }
        s.set_contact(ANA, c("Ana"), true, 200);
        s.settle_contacts(200 + CONTACTS_SETTLE);
        assert_eq!(s.contact_addresses().len(), 5);
        // A conexão caiu no meio: também não.
        s.set_contact(ANA, c("Ana"), true, 300);
        s.set_contact("5511000000001@s.whatsapp.net", c("1"), true, 300);
        s.set_contact("5511000000002@s.whatsapp.net", c("2"), true, 300);
        s.abort_contacts_sync();
        s.settle_contacts(300 + CONTACTS_SETTLE);
        assert_eq!(s.contact_addresses().len(), 5);
    }

    #[test]
    fn old_lid_author_is_found_by_the_number() {
        // `status.json` de antes: autor pelo LID com o par já conhecido.
        let now = unix_now();
        let mut s = Store::empty(&tmp());
        s.learn(ANA_LID, ANA);
        s.stories.push(Story {
            msg: Msg {
                id: "old".into(),
                ts: now - 5,
                ..Msg::default()
            },
            author: ANA_LID.into(),
            ..Story::default()
        });
        // Visto pelo número (a tela) e apagado pelo autor com o número.
        assert!(s.status_seen(ANA, "old"));
        assert!(s.add_status(
            &status(
                ANA,
                None,
                "r",
                now,
                Parsed::Revoke {
                    target: "old".into()
                }
            ),
            now
        ));
        assert!(s.status("old").is_none());
    }

    #[test]
    fn lid_author_is_rekeyed_revoked_and_locked() {
        let now = unix_now();
        let mut s = Store::empty(&tmp());
        // Chegou pelo LID sem o número: guardado no LID.
        assert!(s.add_status(&status(ANA_LID, None, "a1", now - 5, text("oi")), now));
        assert!(s.add_status(&status(ANA_LID, None, "a2", now - 4, text("de novo")), now));
        // A conversa trancada é pelo número; o par ainda é desconhecido.
        s.set_locked(ANA, true);
        assert!(!s.person_locked(ANA_LID));
        // O par chega: o autor passa ao número e a trava vale.
        s.learn(ANA_LID, ANA);
        assert!(s.person_locked(ANA_LID));
        let (authors, _) = s.statuses(now);
        assert_eq!(authors[0].jid, ANA);
        // A revogação pelo LID (ou pelo número) acha o status.
        assert!(s.add_status(
            &status(
                ANA_LID,
                Some(ANA),
                "r",
                now,
                Parsed::Revoke {
                    target: "a1".into()
                }
            ),
            now
        ));
        assert!(s.status("a1").is_none() && s.status("a2").is_some());
    }
}
