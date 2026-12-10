//! Modelos que o Papeo sabe baixar (spec 58, R1 e R2): de onde, em que
//! revisão, e o tamanho e o SHA-256 de cada arquivo. Nada fora desta lista
//! é baixado nem aberto.

/// Um arquivo do modelo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    pub name: &'static str,
    pub bytes: u64,
    /// SHA-256 em hexadecimal minúsculo.
    pub sha256: &'static str,
}

/// Um modelo do Whisper (pesos originais da OpenAI, licença Apache-2.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// Nome curto: vira o nome da pasta.
    pub id: &'static str,
    /// Repositório em `huggingface.co`.
    pub repo: &'static str,
    /// Revisão fixa (commit) do repositório.
    pub revision: &'static str,
    pub files: [ModelFile; 3],
    /// Memória que a transcrição chegou a usar no teste, em bytes (para a
    /// tela).
    pub memory: u64,
    /// Teto de memória do processo que transcreve, em bytes.
    pub memory_limit: u64,
}

/// O vocabulário é o mesmo arquivo nos dois modelos.
const TOKENIZER: ModelFile = ModelFile {
    name: "tokenizer.json",
    bytes: 2_480_466,
    sha256: "27fc476bfe7f17299480be2273fc0608e4d5a99aba2ab5dec5374b4482d1a566",
};

pub const MODELS: [Model; 2] = [
    Model {
        id: "base",
        repo: "openai/whisper-base",
        revision: "e37978b90ca9030d5170a5c07aadb050351a65bb",
        files: [
            ModelFile {
                name: "config.json",
                bytes: 1_983,
                sha256: "a153c53883a6799b6f056b4a8d1a515c9926d03994682ba88a7616618d7da0c1",
            },
            TOKENIZER,
            ModelFile {
                name: "model.safetensors",
                bytes: 290_403_936,
                sha256: "07cadb9f25677c8d50df603e66a98fbd842cce45047139baeb16e6219a1e807b",
            },
        ],
        memory: 600 << 20,
        memory_limit: 1536 << 20,
    },
    Model {
        id: "small",
        repo: "openai/whisper-small",
        revision: "973afd24965f72e36ca33b3055d56a652f456b4d",
        files: [
            ModelFile {
                name: "config.json",
                bytes: 1_967,
                sha256: "e6a2b489da1b5aed65a8eb8d1e7466fa867ad5643a8bc138ba708bd56b2875c4",
            },
            TOKENIZER,
            ModelFile {
                name: "model.safetensors",
                bytes: 966_995_080,
                sha256: "1d7734884874f1a1513ed9aa760a4f8e97aaa02fd6d93a3a85d27b2ae9ca596b",
            },
        ],
        memory: 1900 << 20,
        memory_limit: 3584 << 20,
    },
];

/// O modelo com este nome, se o Papeo o conhece.
pub fn model(id: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.id == id)
}

impl Model {
    /// Tamanho do download, em bytes.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }

    /// Endereço de um arquivo, na revisão fixa.
    pub fn url(&self, file: &ModelFile) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.revision, file.name
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_well_formed() {
        for m in &MODELS {
            assert!(m.id.chars().all(|c| c.is_ascii_lowercase()));
            assert_eq!(m.revision.len(), 40);
            assert!(m.memory < m.memory_limit);
            for f in &m.files {
                assert_eq!(f.sha256.len(), 64);
                assert!(f
                    .sha256
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
                assert!(f.bytes > 0);
                assert!(!f.name.contains(['/', '\\']));
                assert!(m
                    .url(f)
                    .starts_with("https://huggingface.co/openai/whisper-"));
            }
        }
        assert_eq!(model("base").unwrap().bytes(), 292_886_385);
        assert_eq!(model("small").unwrap().bytes(), 969_477_513);
        assert!(model("large").is_none());
        assert!(model("../base").is_none());
    }
}
