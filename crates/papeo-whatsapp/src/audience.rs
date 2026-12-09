//! Para quem vai o status (spec 52, R61): a privacidade de status que o
//! celular sincroniza aplicada à agenda, sempre em LID (como o WhatsApp
//! envia status). Nunca vai para quem a privacidade exclui: na dúvida,
//! recusa.

use serde::Serialize;
use std::collections::HashSet;

/// Teto de destinatários de um status.
pub const RECIPIENTS_MAX: usize = 5000;

/// Privacidade de status escolhida no celular.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AudienceMode {
    /// "Meus contatos".
    Contacts,
    /// "Meus contatos, exceto…".
    Except,
    /// "Compartilhar só com…".
    Only,
    /// "Amigos próximos" (não publicamos daqui).
    CloseFriends,
    /// Lista personalizada (não publicamos daqui).
    Custom,
}

/// Por que não dá para publicar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudienceProblem {
    /// A privacidade ainda não chegou do celular.
    Unknown,
    /// "Amigos próximos" ou lista personalizada.
    Unsupported,
    /// Falta a agenda ("Meus contatos" e "exceto").
    NoContacts,
    /// Alguém da lista "exceto" sem LID conhecido: não dá para garantir que
    /// fica de fora.
    Unresolved,
    /// Ninguém para receber.
    Empty,
    /// Mais de `RECIPIENTS_MAX`.
    TooMany(usize),
}

/// Uma pessoa: todos os endereços conhecidos (número, LID) e o LID que o
/// WhatsApp usa para ela, se conhecido.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Person {
    pub addresses: Vec<String>,
    pub lid: Option<String>,
}

/// Destinatários (LID) do status. `contacts` é a agenda; `list`, a lista do
/// modo ("exceto" ou "só com"); `blocked`, os bloqueados, que nunca recebem
/// (pelo LID ou por qualquer endereço em comum).
pub fn recipients(
    mode: AudienceMode,
    contacts: &[Person],
    list: &[Person],
    blocked: &[Person],
) -> Result<Vec<String>, AudienceProblem> {
    let block_lids: HashSet<&str> = blocked.iter().filter_map(|p| p.lid.as_deref()).collect();
    let block_addresses: HashSet<&str> = blocked
        .iter()
        .flat_map(|p| p.addresses.iter().map(String::as_str))
        .collect();
    let is_blocked = |p: &Person, lid: &str| {
        block_lids.contains(lid)
            || p.addresses
                .iter()
                .any(|a| block_addresses.contains(a.as_str()))
    };
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut add = |lid: &String| {
        if seen.insert(lid.clone()) {
            out.push(lid.clone());
        }
    };
    match mode {
        AudienceMode::CloseFriends | AudienceMode::Custom => {
            return Err(AudienceProblem::Unsupported);
        }
        AudienceMode::Only => {
            for p in list {
                if let Some(lid) = &p.lid {
                    if !is_blocked(p, lid) {
                        add(lid);
                    }
                }
            }
        }
        AudienceMode::Contacts | AudienceMode::Except => {
            if contacts.is_empty() {
                return Err(AudienceProblem::NoContacts);
            }
            let mut deny_lids: HashSet<&str> = HashSet::new();
            let mut deny_addresses: HashSet<&str> = HashSet::new();
            if mode == AudienceMode::Except {
                for p in list {
                    let Some(lid) = &p.lid else {
                        return Err(AudienceProblem::Unresolved);
                    };
                    deny_lids.insert(lid);
                    deny_addresses.extend(p.addresses.iter().map(String::as_str));
                }
            }
            for p in contacts {
                let Some(lid) = &p.lid else {
                    continue;
                };
                let denied = deny_lids.contains(lid.as_str())
                    || p.addresses
                        .iter()
                        .any(|a| deny_addresses.contains(a.as_str()))
                    || is_blocked(p, lid);
                if !denied {
                    add(lid);
                }
            }
        }
    }
    if out.is_empty() {
        return Err(AudienceProblem::Empty);
    }
    if out.len() > RECIPIENTS_MAX {
        return Err(AudienceProblem::TooMany(out.len()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(addresses: &[&str], lid: Option<&str>) -> Person {
        Person {
            addresses: addresses.iter().map(|s| s.to_string()).collect(),
            lid: lid.map(str::to_owned),
        }
    }

    #[test]
    fn except_never_reaches_the_excluded() {
        let contacts = [
            p(&["1@s.whatsapp.net", "11@lid"], Some("11@lid")),
            p(&["2@s.whatsapp.net"], Some("22@lid")),
            p(&["3@s.whatsapp.net"], Some("33@lid")),
            p(&["4@s.whatsapp.net"], None),
        ];
        // Excluído pelo LID e pelo número.
        let list = [
            p(&["22@lid"], Some("22@lid")),
            p(&["3@s.whatsapp.net"], Some("33@lid")),
        ];
        let got = recipients(AudienceMode::Except, &contacts, &list, &[]).unwrap();
        assert_eq!(got, vec!["11@lid".to_owned()], "sem LID não recebe");
        // Excluído sem LID conhecido: recusa.
        let unknown = [p(&["5@s.whatsapp.net"], None)];
        assert_eq!(
            recipients(AudienceMode::Except, &contacts, &unknown, &[]),
            Err(AudienceProblem::Unresolved)
        );
    }

    #[test]
    fn modes_and_limits() {
        let contacts = [
            p(&["1@s.whatsapp.net"], Some("11@lid")),
            p(&["1@s.whatsapp.net"], Some("11@lid")),
        ];
        assert_eq!(
            recipients(AudienceMode::Contacts, &contacts, &[], &[]).unwrap(),
            vec!["11@lid".to_owned()],
            "sem repetir"
        );
        assert_eq!(
            recipients(AudienceMode::Contacts, &[], &[], &[]),
            Err(AudienceProblem::NoContacts)
        );
        let only = [
            p(&["9@s.whatsapp.net"], Some("99@lid")),
            p(&["8@s.whatsapp.net"], None),
        ];
        assert_eq!(
            recipients(AudienceMode::Only, &[], &only, &[]).unwrap(),
            vec!["99@lid".to_owned()]
        );
        assert_eq!(
            recipients(AudienceMode::Only, &[], &[], &[]),
            Err(AudienceProblem::Empty)
        );
        assert_eq!(
            recipients(AudienceMode::CloseFriends, &contacts, &[], &[]),
            Err(AudienceProblem::Unsupported)
        );
        let many: Vec<Person> = (0..=RECIPIENTS_MAX)
            .map(|i| p(&[], Some(&format!("{i}@lid"))))
            .collect();
        assert_eq!(
            recipients(AudienceMode::Contacts, &many, &[], &[]),
            Err(AudienceProblem::TooMany(RECIPIENTS_MAX + 1))
        );
    }

    #[test]
    fn blocked_never_receive() {
        let contacts = [
            p(&["1@s.whatsapp.net"], Some("11@lid")),
            p(&["2@s.whatsapp.net"], Some("22@lid")),
            p(&["3@s.whatsapp.net"], Some("33@lid")),
        ];
        // Bloqueado pelo LID e pelo número (sem LID conhecido).
        let blocked = [
            p(&["22@lid"], Some("22@lid")),
            p(&["3@s.whatsapp.net"], None),
        ];
        for mode in [AudienceMode::Contacts, AudienceMode::Except] {
            assert_eq!(
                recipients(mode, &contacts, &[], &blocked).unwrap(),
                vec!["11@lid".to_owned()]
            );
        }
        assert_eq!(
            recipients(AudienceMode::Only, &[], &contacts, &blocked).unwrap(),
            vec!["11@lid".to_owned()]
        );
    }
}
