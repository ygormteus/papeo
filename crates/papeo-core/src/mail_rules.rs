//! Regras para e-mails novos (spec 71): condição de remetente, destinatário
//! e assunto; mover, marcar como lida ou com estrela. Nunca exclui.
use crate::i18n::tr;
use crate::mail_search::SearchTerms;
use crate::mailbox::{Addr, Summary};
use serde::{Deserialize, Serialize};

/// Regras por conta.
pub const RULES_MAX: usize = 50;
const PATTERN_MAX: usize = 200;
const FOLDER_MAX: usize = crate::mailbox::FOLDER_PATH_MAX;

fn yes() -> bool {
    true
}

fn is_true(on: &bool) -> bool {
    *on
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailRule {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subject: String,
    /// Pasta de destino (caminho do servidor); vazio: não move.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flagged: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    crate::clip(text.trim(), PATTERN_MAX)
}

/// Endereço inteiro (`a@b.c`) vale por igualdade: "ana@x.com" não pega
/// "mariana@x.com". `@x.com` vale pelo domínio. O resto, por trecho do nome
/// ou do endereço.
fn addr_matches(pattern: &str, addr: &Addr) -> bool {
    let p = pattern.to_lowercase();
    let email = addr.email.trim().to_lowercase();
    match p.split_once('@') {
        Some((local, domain))
            if !local.is_empty() && domain.contains('.') && !p.contains(char::is_whitespace) =>
        {
            email == p
        }
        Some(("", _)) => email.ends_with(&p),
        _ => email.contains(&p) || addr.name.to_lowercase().contains(&p),
    }
}

impl MailRule {
    pub fn sanitized(mut self) -> Result<Self, String> {
        self.from = clean(&self.from);
        self.to = clean(&self.to);
        self.subject = clean(&self.subject);
        if self.from.is_empty() && self.to.is_empty() && self.subject.is_empty() {
            return Err(tr("Informe de quem, para quem ou o assunto da regra.").into());
        }
        if self.folder.len() > FOLDER_MAX || self.folder.chars().any(char::is_control) {
            return Err(tr("Pasta inválida.").into());
        }
        if self.folder.is_empty() && !self.seen && !self.flagged {
            return Err(tr("Escolha o que a regra faz.").into());
        }
        Ok(self)
    }

    pub fn matches(&self, m: &Summary) -> bool {
        let any = !(self.from.is_empty() && self.to.is_empty() && self.subject.is_empty());
        any && (self.from.is_empty() || addr_matches(&self.from, &m.from))
            && (self.to.is_empty()
                || m.to
                    .iter()
                    .chain(m.cc.iter().flatten())
                    .any(|a| addr_matches(&self.to, a)))
            && (self.subject.is_empty()
                || m.subject
                    .to_lowercase()
                    .contains(&self.subject.to_lowercase()))
    }

    /// Primeira peneira no servidor; `matches` confirma.
    pub(crate) fn terms(&self) -> SearchTerms {
        SearchTerms {
            from: self.from.clone(),
            to: self.to.clone(),
            subject: self.subject.clone(),
            ..Default::default()
        }
    }
}

/// Regras vindas da tela: uma inválida é erro.
pub fn checked(rules: Vec<MailRule>) -> Result<Vec<MailRule>, String> {
    if rules.len() > RULES_MAX {
        return Err(tr("Regras demais.").into());
    }
    rules.into_iter().map(MailRule::sanitized).collect()
}

/// Regras de um arquivo ou backup: as inválidas saem.
pub fn kept(rules: Vec<MailRule>) -> Vec<MailRule> {
    rules
        .into_iter()
        .filter_map(|r| r.sanitized().ok())
        .take(RULES_MAX)
        .collect()
}

/// As regras que levam a uma pasta renomeada seguem o nome novo (spec 73,
/// R3). `true`: alguma mudou.
pub fn follow_folder(rules: &mut [MailRule], renamed: &crate::mailbox::Renamed) -> bool {
    let mut changed = false;
    for rule in rules {
        if let Some(new) = renamed.apply(&rule.folder) {
            changed |= new != rule.folder;
            rule.folder = new;
        }
    }
    changed
}

/// Marca de uma mensagem já tratada, estável entre pastas e versões
/// (FNV-1a). Devolvida pela pessoa à Caixa de Entrada, ela ganha outro UID;
/// a regra não a leva de novo.
pub fn mark(m: &Summary) -> String {
    let id = if m.message_id.is_empty() {
        format!("{}\n{}\n{}\n{}", m.date, m.size, m.from.email, m.subject)
    } else {
        m.message_id.clone()
    };
    fnv(id.as_bytes())
}

/// FNV-1a em hexadecimal: estável entre versões, sem uso de segurança.
pub fn fnv(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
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

    fn rule(from: &str) -> MailRule {
        MailRule {
            from: from.into(),
            to: String::new(),
            subject: String::new(),
            folder: "Avisos".into(),
            seen: false,
            flagged: false,
            enabled: true,
        }
    }

    #[test]
    fn whole_addresses_match_exactly_and_pieces_match_inside() {
        let m = Summary {
            from: addr("Mariana Lima", "mariana@loja.com"),
            to: vec![addr("", "eu@casa.com")],
            cc: Some(vec![addr("", "time@casa.com")]),
            subject: "Sua Fatura de MAIO".into(),
            ..Default::default()
        };
        assert!(rule("MARIANA@loja.com").matches(&m));
        assert!(!rule("ana@loja.com").matches(&m));
        assert!(rule("@loja.com").matches(&m));
        assert!(!rule("@ja.com").matches(&m));
        assert!(rule("lima").matches(&m));
        assert!(!rule("").matches(&m));
        let mut r = rule("@loja.com");
        r.subject = "fatura".into();
        r.to = "time@casa.com".into();
        assert!(r.matches(&m));
        r.subject = "recibo".into();
        assert!(!r.matches(&m));
    }

    #[test]
    fn rules_need_a_condition_and_an_action() {
        assert!(rule(" ").sanitized().is_err());
        let mut idle = rule("ana");
        idle.folder.clear();
        assert!(idle.clone().sanitized().is_err());
        idle.seen = true;
        assert!(idle.sanitized().is_ok());
        assert_eq!(kept(vec![rule(""), rule("ana")]).len(), 1);
        assert!(checked(vec![rule("ana"); RULES_MAX + 1]).is_err());
        let old: MailRule = serde_json::from_str(r#"{"from":"a","seen":true}"#).unwrap();
        assert!(old.enabled);
    }

    #[test]
    fn rules_follow_a_renamed_folder() {
        let renamed = crate::mailbox::Renamed {
            from: "Avisos".into(),
            to: "Banco".into(),
            delimiter: Some('/'),
        };
        let mut rules = ["Avisos", "Avisos/2026", "Avisos2", ""].map(|folder| MailRule {
            folder: folder.into(),
            ..rule("a")
        });
        assert!(follow_folder(&mut rules, &renamed));
        assert_eq!(
            rules.each_ref().map(|r| r.folder.as_str()),
            ["Banco", "Banco/2026", "Avisos2", ""]
        );
        assert!(!follow_folder(&mut rules, &renamed));
    }
}
