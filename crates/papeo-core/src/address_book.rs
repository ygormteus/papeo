//! Endereços que cada conta de e-mail já usou (spec 25): para completar
//! Para, Cc e Cco no leitor. Vêm dos e-mails enviados, abertos e listados;
//! ficam só neste computador (fora do backup e da sincronização).

use crate::mailbox::Addr;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Endereços guardados por conta (os de menor uso saem primeiro).
pub const BOOK_MAX: usize = 3000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownAddress {
    pub email: String,
    #[serde(default)]
    pub name: String,
    /// Vezes que a pessoa escreveu para este endereço.
    #[serde(default)]
    pub sent: u32,
    /// Vezes que o endereço apareceu num e-mail recebido.
    #[serde(default)]
    pub received: u32,
    /// Última vez (segundos desde 1970).
    #[serde(default)]
    pub last: i64,
    /// A pessoa disse que conhece este endereço (spec 70, R4).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trusted: bool,
}

/// Remetente que pede atenção (spec 70).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Suspicion {
    /// O nome é o de alguém para quem a pessoa já escreveu, em outro
    /// endereço.
    Known { email: String },
    /// O nome mostra um endereço que não é o de quem escreveu.
    Shown { email: String },
}

/// Provedores em que qualquer um abre conta: domínio igual não diz nada.
const PUBLIC: [&str; 16] = [
    "gmail.",
    "googlemail.",
    "hotmail.",
    "outlook.",
    "live.",
    "msn.",
    "yahoo.",
    "ymail.",
    "icloud.",
    "me.com",
    "proton.",
    "protonmail.",
    "uol.com.br",
    "bol.com.br",
    "terra.com.br",
    "ig.com.br",
];

fn domain(email: &str) -> String {
    email
        .rsplit_once('@')
        .map(|(_, d)| d.trim().to_lowercase())
        .unwrap_or_default()
}

/// Mesma casa: domínio igual ou um dentro do outro, fora dos públicos.
fn same_house(a: &str, b: &str) -> bool {
    let (a, b) = (domain(a), domain(b));
    let inside = |x: &str, y: &str| x.strip_suffix(y).is_some_and(|rest| rest.ends_with('.'));
    !a.is_empty()
        && !b.is_empty()
        && !PUBLIC.iter().any(|p| a.starts_with(p) || b.starts_with(p))
        && (a == b || inside(&a, &b) || inside(&b, &a))
}

/// Nome para comparar: sem acento, caixa, pontuação nem marcas invisíveis.
fn plain_name(name: &str) -> String {
    let flat: String = name
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => Some('a'),
            'é' | 'è' | 'ê' | 'ë' => Some('e'),
            'í' | 'ì' | 'î' | 'ï' => Some('i'),
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => Some('o'),
            'ú' | 'ù' | 'û' | 'ü' => Some('u'),
            'ç' => Some('c'),
            'ñ' => Some('n'),
            c if c.is_alphanumeric() => Some(c),
            c if c.is_whitespace() || c.is_ascii_punctuation() => Some(' '),
            _ => None,
        })
        .collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Endereço escrito dentro de um nome.
fn shown_address(name: &str) -> Option<String> {
    name.split(|c: char| c.is_whitespace() || "<>()[]\"',;:".contains(c))
        .map(|w| w.trim_matches('.'))
        .find(|w| valid(w))
        .map(str::to_lowercase)
}

impl KnownAddress {
    fn score(&self) -> u64 {
        u64::from(self.trusted) * 1_000
            + u64::from(self.sent) * 20
            + u64::from(self.received.min(50))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountBook {
    /// Já leu os enviados antigos (uma vez por conta).
    #[serde(default)]
    pub backfilled: bool,
    #[serde(default)]
    pub addresses: Vec<KnownAddress>,
}

/// Como o endereço apareceu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Sent,
    Received,
}

/// Endereços de robôs: não servem para escrever.
fn automated(email: &str) -> bool {
    let local = email.split('@').next().unwrap_or_default();
    [
        "noreply",
        "no-reply",
        "no_reply",
        "donotreply",
        "do-not-reply",
        "do_not_reply",
        "mailer-daemon",
        "postmaster",
        "bounce",
        "naoresponda",
        "nao-responda",
        "nao_responda",
    ]
    .iter()
    .any(|robot| local.contains(robot))
}

fn valid(email: &str) -> bool {
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && email.len() <= 254
        && !email
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>,;\"".contains(c))
}

/// Nome que vale guardar: sem aspas, diferente do endereço.
fn clean_name(name: &str, email: &str) -> String {
    let name: String = name
        .trim()
        .trim_matches(['"', '\''])
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    let name = name.trim();
    if name.eq_ignore_ascii_case(email) || name.contains('@') {
        String::new()
    } else {
        name.to_owned()
    }
}

impl AccountBook {
    /// Registra um endereço; `own` é o da própria conta (não entra).
    /// Devolve se algo mudou.
    pub fn note(&mut self, addr: &Addr, how: Seen, when: i64, own: &str) -> bool {
        let email = addr.email.trim();
        if !valid(email)
            || email.eq_ignore_ascii_case(own.trim())
            || automated(&email.to_lowercase())
        {
            return false;
        }
        let name = clean_name(&addr.name, email);
        let entry = match self
            .addresses
            .iter_mut()
            .find(|a| a.email.eq_ignore_ascii_case(email))
        {
            Some(entry) => entry,
            None => {
                self.addresses.push(KnownAddress {
                    email: email.to_owned(),
                    ..Default::default()
                });
                self.addresses.last_mut().expect("acabou de entrar")
            }
        };
        // O nome de quem a pessoa escreveu vale mais que o do remetente.
        if !name.is_empty() && (entry.name.is_empty() || how == Seen::Sent) {
            entry.name = name;
        }
        match how {
            Seen::Sent => entry.sent = entry.sent.saturating_add(1),
            Seen::Received => entry.received = entry.received.saturating_add(1),
        }
        entry.last = entry.last.max(when);
        if self.addresses.len() > BOOK_MAX + BOOK_MAX / 10 {
            self.trim();
        }
        true
    }

    /// O remetente pede atenção (spec 70, R1, R2, R5)? Robôs que mandam em
    /// nome de alguém (avisos de sites) e listas ficam de fora do nome igual.
    pub fn suspicion(&self, from: &Addr) -> Option<Suspicion> {
        let email = from.email.trim();
        if self
            .addresses
            .iter()
            .any(|a| a.email.eq_ignore_ascii_case(email) && (a.trusted || a.sent > 0))
        {
            return None;
        }
        let via = from.name.to_lowercase().contains(" via ");
        if let Some(shown) = shown_address(&from.name) {
            if !via && !shown.eq_ignore_ascii_case(email) && !same_house(&shown, email) {
                return Some(Suspicion::Shown { email: shown });
            }
        }
        let name = plain_name(&from.name);
        let local = email.split('@').next().unwrap_or_default().to_lowercase();
        if via || !name.contains(' ') || automated(&local) || local.contains("notif") {
            return None;
        }
        let known: Vec<&KnownAddress> = self
            .addresses
            .iter()
            .filter(|a| a.sent > 0 && plain_name(&a.name) == name)
            .collect();
        if known.iter().any(|a| same_house(&a.email, email)) {
            return None;
        }
        known
            .into_iter()
            .max_by_key(|a| a.score())
            .map(|a| Suspicion::Known {
                email: a.email.clone(),
            })
    }

    /// "Conheço este endereço" (spec 70, R4).
    pub fn trust(&mut self, from: &Addr, when: i64) -> bool {
        let email = from.email.trim();
        if !valid(email) {
            return false;
        }
        match self
            .addresses
            .iter_mut()
            .find(|a| a.email.eq_ignore_ascii_case(email))
        {
            Some(entry) => entry.trusted = true,
            None => self.addresses.push(KnownAddress {
                email: email.to_owned(),
                name: clean_name(&from.name, email),
                last: when,
                trusted: true,
                ..Default::default()
            }),
        }
        true
    }

    fn trim(&mut self) {
        self.addresses
            .sort_by(|a, b| b.score().cmp(&a.score()).then(b.last.cmp(&a.last)));
        self.addresses.truncate(BOOK_MAX);
    }

    /// Endereços que combinam com o que foi digitado: começo do endereço,
    /// do nome ou de uma palavra do nome; os mais usados primeiro.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Addr> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u8, &KnownAddress)> = self
            .addresses
            .iter()
            .filter_map(|a| {
                let email = a.email.to_lowercase();
                let name = a.name.to_lowercase();
                let rank = if email.starts_with(&q) || name.starts_with(&q) {
                    0
                } else if name.split_whitespace().any(|w| w.starts_with(&q))
                    || email.split(['.', '_', '-', '@']).any(|w| w.starts_with(&q))
                {
                    1
                } else if q.chars().count() >= 3 && (email.contains(&q) || name.contains(&q)) {
                    2
                } else {
                    return None;
                };
                Some((rank, a))
            })
            .collect();
        found.sort_by(|(ra, a), (rb, b)| {
            ra.cmp(rb)
                .then(b.score().cmp(&a.score()))
                .then(b.last.cmp(&a.last))
        });
        found
            .into_iter()
            .take(limit)
            .map(|(_, a)| Addr {
                name: a.name.clone(),
                email: a.email.clone(),
            })
            .collect()
    }
}

/// O arquivo inteiro: um caderno por conta (pelo `id` do serviço).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressBook {
    #[serde(default)]
    pub accounts: BTreeMap<String, AccountBook>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(name: &str, email: &str) -> Addr {
        Addr {
            name: name.into(),
            email: email.into(),
        }
    }

    #[test]
    fn keeps_people_and_skips_robots_and_self() {
        let mut book = AccountBook::default();
        assert!(book.note(
            &addr("Ana Souza", "ana@exemplo.com"),
            Seen::Received,
            1,
            "eu@exemplo.com"
        ));
        assert!(!book.note(&addr("", "eu@exemplo.com"), Seen::Sent, 1, "EU@exemplo.com"));
        assert!(!book.note(
            &addr("Banco", "no-reply@banco.com"),
            Seen::Received,
            1,
            "eu@exemplo.com"
        ));
        assert!(!book.note(&addr("", "sem-arroba"), Seen::Received, 1, "eu@exemplo.com"));
        assert!(!book.note(&addr("", "a@b@c.com"), Seen::Received, 1, "eu@exemplo.com"));
        assert_eq!(book.addresses.len(), 1);
        // Mesmo endereço com outra caixa: um só; o nome de quem recebeu
        // mensagem da pessoa vale mais.
        book.note(
            &addr("Ana S.", "ANA@exemplo.com"),
            Seen::Sent,
            5,
            "eu@exemplo.com",
        );
        assert_eq!(book.addresses.len(), 1);
        assert_eq!(book.addresses[0].name, "Ana S.");
        assert_eq!(
            (
                book.addresses[0].sent,
                book.addresses[0].received,
                book.addresses[0].last
            ),
            (1, 1, 5)
        );
        // Nome igual ao endereço não vale como nome.
        book.note(&addr("carlos@x.com", "carlos@x.com"), Seen::Received, 1, "");
        assert_eq!(book.addresses[1].name, "");
    }

    #[test]
    fn warns_when_a_known_name_comes_from_another_address() {
        let mut book = AccountBook::default();
        book.note(
            &addr("João da Silva", "joao@empresa.com"),
            Seen::Sent,
            1,
            "",
        );
        book.note(&addr("Ana", "ana@gmail.com"), Seen::Sent, 1, "");
        book.note(&addr("Rui Reis", "rui@x.com"), Seen::Received, 1, "");
        let known = |name: &str, email: &str| book.suspicion(&addr(name, email));
        assert_eq!(
            known("Joao  da SILVA", "joao.empresa@gmail.com"),
            Some(Suspicion::Known {
                email: "joao@empresa.com".into()
            })
        );
        // O verdadeiro, o da mesma empresa, uma palavra só, nome que a
        // pessoa nunca escreveu e aviso automático de um site.
        assert_eq!(known("João da Silva", "JOAO@empresa.com"), None);
        assert_eq!(known("João da Silva", "js@rh.empresa.com"), None);
        assert_eq!(known("Ana", "ana@outra.com"), None);
        assert_eq!(known("Rui Reis", "rui@y.com"), None);
        assert_eq!(known("João da Silva", "notifications@site.com"), None);
        assert_eq!(known("João da Silva via Docs", "docs@site.com"), None);
    }

    #[test]
    fn warns_when_the_name_shows_another_address_until_trusted() {
        let mut book = AccountBook::default();
        let fake = addr("suporte@banco.com", "x@golpe.net");
        assert_eq!(
            book.suspicion(&fake),
            Some(Suspicion::Shown {
                email: "suporte@banco.com".into()
            })
        );
        assert_eq!(
            book.suspicion(&addr("Loja <a@loja.com>", "b@loja.com")),
            None
        );
        // Gmail igual não é a mesma casa.
        assert!(book
            .suspicion(&addr("a@gmail.com", "b@gmail.com"))
            .is_some());
        assert!(book.trust(&fake, 1));
        assert_eq!(book.suspicion(&fake), None);
        assert!(!book.trust(&addr("", "nada"), 1));
    }

    #[test]
    fn search_ranks_prefix_and_use() {
        let mut book = AccountBook::default();
        book.note(&addr("Mariana Lima", "mari@x.com"), Seen::Received, 1, "");
        book.note(&addr("Ana Maria", "ana@x.com"), Seen::Sent, 1, "");
        book.note(&addr("", "contato.marcos@y.com"), Seen::Received, 1, "");
        book.note(&addr("Pedro", "pedro@marte.com"), Seen::Received, 1, "");
        let emails = |q: &str| {
            book.search(q, 10)
                .into_iter()
                .map(|a| a.email)
                .collect::<Vec<_>>()
        };
        // Começo do nome/endereço antes de palavra do meio.
        assert_eq!(
            emails("mar"),
            [
                "mari@x.com",
                "ana@x.com",
                "contato.marcos@y.com",
                "pedro@marte.com"
            ]
        );
        assert_eq!(
            emails("ma"),
            [
                "mari@x.com",
                "ana@x.com",
                "contato.marcos@y.com",
                "pedro@marte.com"
            ]
        );
        assert!(emails("").is_empty());
        assert!(emails("zz").is_empty());
        // Duas letras no meio não bastam; três sim.
        assert!(emails("ri").is_empty());
        assert_eq!(emails("ria"), ["ana@x.com", "mari@x.com"]);
        assert_eq!(book.search("ma", 2).len(), 2);
    }

    #[test]
    fn trims_the_least_used() {
        let mut book = AccountBook::default();
        book.note(&addr("", "fica@x.com"), Seen::Sent, 1, "");
        for i in 0..(BOOK_MAX + BOOK_MAX / 10) {
            book.note(
                &addr("", &format!("p{i}@x.com")),
                Seen::Received,
                i as i64,
                "",
            );
        }
        assert!(book.addresses.len() <= BOOK_MAX);
        assert!(book.addresses.iter().any(|a| a.email == "fica@x.com"));
    }
}
