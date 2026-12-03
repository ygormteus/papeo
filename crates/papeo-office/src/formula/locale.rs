//! Idioma das fórmulas (spec 35 R12): nomes de função, separadores,
//! verdadeiro/falso e erros. O arquivo sempre guarda a forma em inglês.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Locale {
    /// Como o arquivo grava e o Excel em inglês mostra.
    En,
    /// Excel em português do Brasil.
    PtBr,
}

impl Locale {
    pub fn decimal(self) -> char {
        match self {
            Locale::En => '.',
            Locale::PtBr => ',',
        }
    }

    pub fn arg_sep(self) -> char {
        match self {
            Locale::En => ',',
            Locale::PtBr => ';',
        }
    }

    /// Separador de colunas numa constante de matriz.
    pub fn array_col_sep(self) -> char {
        match self {
            Locale::En => ',',
            Locale::PtBr => '\\',
        }
    }

    pub fn array_row_sep(self) -> char {
        ';'
    }

    pub fn bool_name(self, b: bool) -> &'static str {
        match (self, b) {
            (Locale::En, true) => "TRUE",
            (Locale::En, false) => "FALSE",
            (Locale::PtBr, true) => "VERDADEIRO",
            (Locale::PtBr, false) => "FALSO",
        }
    }

    pub fn parse_bool(self, word: &str) -> Option<bool> {
        let up = word.to_uppercase();
        [true, false].into_iter().find(|&b| self.bool_name(b) == up)
    }

    pub fn error_name(self, e: super::ErrorKind) -> &'static str {
        match self {
            Locale::En => e.en(),
            Locale::PtBr => e.pt(),
        }
    }

    /// Nome da função no idioma → nome em inglês (maiúsculo, sem `_xlfn.`).
    pub fn function_to_en(self, name: &str) -> Option<&'static str> {
        let up = name.to_uppercase();
        let mut up = up.as_str();
        // `_xlfn._xlws.FILTER`: os dois prefixos, em qualquer ordem e caixa.
        while let Some(rest) = up
            .strip_prefix("_XLFN.")
            .or_else(|| up.strip_prefix("_XLWS."))
        {
            up = rest;
        }
        let t = tables();
        let i = match self {
            Locale::En => t.en.get(up).copied(),
            // Sem acento (`UNICO`, `SEQUENCIA`) também vale (spec 45, R17).
            Locale::PtBr => {
                t.pt.get(up)
                    .or_else(|| t.pt_plain.get(&strip_accents(up)))
                    .copied()
            }
        };
        i.map(|i| FUNCTIONS[i].0)
    }

    /// Nome em inglês → nome no idioma (sem `_xlfn.`).
    pub fn function_from_en(self, en: &str) -> Option<&'static str> {
        let i = *tables().en.get(en)?;
        Some(match self {
            Locale::En => FUNCTIONS[i].0,
            Locale::PtBr => FUNCTIONS[i].1,
        })
    }
}

/// Prefixo que o arquivo exige antes da função: `_xlfn.` nas funções do
/// Excel 2010 em diante e `_xlfn._xlws.` em FILTER e SORT (spec 45, R16).
pub fn file_prefix(en: &str) -> &'static str {
    match tables().en.get(en).map(|&i| FUNCTIONS[i].2) {
        Some(XLFN) => "_xlfn.",
        Some(XLWS) => "_xlfn._xlws.",
        _ => "",
    }
}

/// Letras sem acento (para aceitar `UNICO` por `ÚNICO`).
fn strip_accents(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'Ç' => 'C',
            c => c,
        })
        .collect()
}

/// Funções conhecidas pelo idioma (calculadas ou não pelo Papeo).
pub fn is_known_function(en: &str) -> bool {
    tables().en.contains_key(en)
}

struct Tables {
    en: HashMap<&'static str, usize>,
    pt: HashMap<String, usize>,
    /// Nome em português sem acento, quando não colide com outro.
    pt_plain: HashMap<String, usize>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut en = HashMap::new();
        let mut pt = HashMap::new();
        let mut plain: HashMap<String, Option<usize>> = HashMap::new();
        for (i, (e, p, _)) in FUNCTIONS.iter().enumerate() {
            en.insert(*e, i);
            let up = p.to_uppercase();
            let bare = strip_accents(&up);
            if bare != up {
                plain
                    .entry(bare)
                    .and_modify(|x| *x = None)
                    .or_insert(Some(i));
            }
            pt.insert(up, i);
        }
        let pt_plain = plain
            .into_iter()
            .filter_map(|(k, v)| Some((k, v?)))
            .collect();
        Tables { en, pt, pt_plain }
    })
}

/// Sem prefixo no arquivo.
const NONE: u8 = 0;
/// `_xlfn.` no arquivo.
const XLFN: u8 = 1;
/// `_xlfn._xlws.` no arquivo.
const XLWS: u8 = 2;

/// (inglês, português do Brasil, prefixo no arquivo).
/// Nomes em português conferidos de memória; a conferência contra um Excel
/// pt-BR está pendente (spec 35, anexo A).
pub const FUNCTIONS: &[(&str, &str, u8)] = &[
    // Matemática e trigonometria
    ("ABS", "ABS", NONE),
    ("ACOS", "ACOS", NONE),
    ("ACOSH", "ACOSH", NONE),
    ("AGGREGATE", "AGREGAR", XLFN),
    ("ASIN", "ASEN", NONE),
    ("ASINH", "ASENH", NONE),
    ("ATAN", "ATAN", NONE),
    ("ATAN2", "ATAN2", NONE),
    ("ATANH", "ATANH", NONE),
    ("CEILING", "TETO", NONE),
    ("CEILING.MATH", "TETO.MAT", XLFN),
    ("COMBIN", "COMBIN", NONE),
    ("COS", "COS", NONE),
    ("COSH", "COSH", NONE),
    ("DEGREES", "GRAUS", NONE),
    ("EVEN", "PAR", NONE),
    ("EXP", "EXP", NONE),
    ("FACT", "FATORIAL", NONE),
    ("FLOOR", "ARREDMULTB", NONE),
    ("FLOOR.MATH", "ARREDMULTB.MAT", XLFN),
    ("GCD", "MDC", NONE),
    ("INT", "INT", NONE),
    ("LCM", "MMC", NONE),
    ("LN", "LN", NONE),
    ("LOG", "LOG", NONE),
    ("LOG10", "LOG10", NONE),
    ("MOD", "MOD", NONE),
    ("MROUND", "MARRED", NONE),
    ("ODD", "ÍMPAR", NONE),
    ("PI", "PI", NONE),
    ("POWER", "POTÊNCIA", NONE),
    ("PRODUCT", "MULT", NONE),
    ("QUOTIENT", "QUOCIENTE", NONE),
    ("RADIANS", "RADIANOS", NONE),
    ("RAND", "ALEATÓRIO", NONE),
    ("RANDBETWEEN", "ALEATÓRIOENTRE", NONE),
    ("ROUND", "ARRED", NONE),
    ("ROUNDDOWN", "ARREDONDAR.PARA.BAIXO", NONE),
    ("ROUNDUP", "ARREDONDAR.PARA.CIMA", NONE),
    ("SIGN", "SINAL", NONE),
    ("SIN", "SEN", NONE),
    ("SINH", "SENH", NONE),
    ("SQRT", "RAIZ", NONE),
    ("SUBTOTAL", "SUBTOTAL", NONE),
    ("SUM", "SOMA", NONE),
    ("SUMIF", "SOMASE", NONE),
    ("SUMIFS", "SOMASES", NONE),
    ("SUMPRODUCT", "SOMARPRODUTO", NONE),
    ("SUMSQ", "SOMAQUAD", NONE),
    ("TAN", "TAN", NONE),
    ("TANH", "TANH", NONE),
    ("TRUNC", "TRUNCAR", NONE),
    // Estatística
    ("AVERAGE", "MÉDIA", NONE),
    ("AVERAGEA", "MÉDIAA", NONE),
    ("AVERAGEIF", "MÉDIASE", NONE),
    ("AVERAGEIFS", "MÉDIASES", NONE),
    ("CORREL", "CORREL", NONE),
    ("COUNT", "CONT.NÚM", NONE),
    ("COUNTA", "CONT.VALORES", NONE),
    ("COUNTBLANK", "CONTAR.VAZIO", NONE),
    ("COUNTIF", "CONT.SE", NONE),
    ("COUNTIFS", "CONT.SES", NONE),
    ("LARGE", "MAIOR", NONE),
    ("MAX", "MÁXIMO", NONE),
    ("MAXA", "MÁXIMOA", NONE),
    ("MAXIFS", "MÁXIMOSES", XLFN),
    ("MEDIAN", "MED", NONE),
    ("MIN", "MÍNIMO", NONE),
    ("MINA", "MÍNIMOA", NONE),
    ("MINIFS", "MÍNIMOSES", XLFN),
    ("MODE", "MODO", NONE),
    ("MODE.SNGL", "MODO.ÚNICO", XLFN),
    ("PERCENTILE", "PERCENTIL", NONE),
    ("PERCENTILE.INC", "PERCENTIL.INC", XLFN),
    ("QUARTILE", "QUARTIL", NONE),
    ("QUARTILE.INC", "QUARTIL.INC", XLFN),
    ("RANK", "ORDEM", NONE),
    ("RANK.EQ", "ORDEM.EQ", XLFN),
    ("SMALL", "MENOR", NONE),
    ("STDEV", "DESVPAD", NONE),
    ("STDEV.P", "DESVPAD.P", XLFN),
    ("STDEV.S", "DESVPAD.A", XLFN),
    ("STDEVP", "DESVPADP", NONE),
    ("VAR", "VAR", NONE),
    ("VAR.P", "VAR.P", XLFN),
    ("VAR.S", "VAR.A", XLFN),
    ("VARP", "VARP", NONE),
    // Lógica
    ("AND", "E", NONE),
    ("FALSE", "FALSO", NONE),
    ("IF", "SE", NONE),
    ("IFERROR", "SEERRO", NONE),
    ("IFNA", "SENÃODISP", XLFN),
    ("IFS", "SES", XLFN),
    ("NOT", "NÃO", NONE),
    ("OR", "OU", NONE),
    ("SWITCH", "PARÂMETRO", XLFN),
    ("TRUE", "VERDADEIRO", NONE),
    ("XOR", "XOU", XLFN),
    // Procura e referência
    ("ADDRESS", "ENDEREÇO", NONE),
    ("CHOOSE", "ESCOLHER", NONE),
    ("COLUMN", "COL", NONE),
    ("COLUMNS", "COLS", NONE),
    ("HLOOKUP", "PROCH", NONE),
    ("INDEX", "ÍNDICE", NONE),
    ("INDIRECT", "INDIRETO", NONE),
    ("LOOKUP", "PROC", NONE),
    ("MATCH", "CORRESP", NONE),
    ("OFFSET", "DESLOC", NONE),
    ("ROW", "LIN", NONE),
    ("ROWS", "LINS", NONE),
    ("TRANSPOSE", "TRANSPOR", NONE),
    ("VLOOKUP", "PROCV", NONE),
    ("XLOOKUP", "PROCX", XLFN),
    ("XMATCH", "CORRESPX", XLFN),
    // Matrizes dinâmicas (spec 45). `ANCHORARRAY(A2)` é `A2#` na tela.
    ("ANCHORARRAY", "ANCHORARRAY", XLFN),
    ("FILTER", "FILTRO", XLWS),
    ("SEQUENCE", "SEQUÊNCIA", XLFN),
    ("SORT", "CLASSIFICAR", XLWS),
    ("SORTBY", "CLASSIFICARPOR", XLFN),
    ("UNIQUE", "ÚNICO", XLFN),
    // Texto
    ("CHAR", "CARACT", NONE),
    ("CLEAN", "TIRAR", NONE),
    ("CODE", "CÓDIGO", NONE),
    ("CONCAT", "CONCAT", XLFN),
    ("CONCATENATE", "CONCATENAR", NONE),
    ("DOLLAR", "MOEDA", NONE),
    ("EXACT", "EXATO", NONE),
    ("FIND", "PROCURAR", NONE),
    ("FIXED", "DEF.NÚM.DEC", NONE),
    ("LEFT", "ESQUERDA", NONE),
    ("LEN", "NÚM.CARACT", NONE),
    ("LOWER", "MINÚSCULA", NONE),
    ("MID", "EXT.TEXTO", NONE),
    ("NUMBERVALUE", "VALORNUMÉRICO", XLFN),
    ("PROPER", "PRI.MAIÚSCULA", NONE),
    ("REPLACE", "MUDAR", NONE),
    ("REPT", "REPT", NONE),
    ("RIGHT", "DIREITA", NONE),
    ("SEARCH", "LOCALIZAR", NONE),
    ("SUBSTITUTE", "SUBSTITUIR", NONE),
    ("T", "T", NONE),
    ("TEXT", "TEXTO", NONE),
    ("TEXTAFTER", "TEXTODEPOIS", XLFN),
    ("TEXTBEFORE", "TEXTOANTES", XLFN),
    ("TEXTJOIN", "UNIRTEXTO", XLFN),
    ("TRIM", "ARRUMAR", NONE),
    ("UNICHAR", "CARACTUNICODE", XLFN),
    ("UNICODE", "UNICODE", XLFN),
    ("UPPER", "MAIÚSCULA", NONE),
    ("VALUE", "VALOR", NONE),
    // Data e hora
    ("DATE", "DATA", NONE),
    ("DATEDIF", "DATADIF", NONE),
    ("DATEVALUE", "DATA.VALOR", NONE),
    ("DAY", "DIA", NONE),
    ("DAYS", "DIAS", XLFN),
    ("DAYS360", "DIAS360", NONE),
    ("EDATE", "DATAM", NONE),
    ("EOMONTH", "FIMMÊS", NONE),
    ("HOUR", "HORA", NONE),
    ("ISOWEEKNUM", "NÚMSEMANAISO", XLFN),
    ("MINUTE", "MINUTO", NONE),
    ("MONTH", "MÊS", NONE),
    ("NETWORKDAYS", "DIATRABALHOTOTAL", NONE),
    ("NETWORKDAYS.INTL", "DIATRABALHOTOTAL.INTL", XLFN),
    ("NOW", "AGORA", NONE),
    ("SECOND", "SEGUNDO", NONE),
    ("TIME", "TEMPO", NONE),
    ("TIMEVALUE", "VALOR.TEMPO", NONE),
    ("TODAY", "HOJE", NONE),
    ("WEEKDAY", "DIA.DA.SEMANA", NONE),
    ("WEEKNUM", "NÚMSEMANA", NONE),
    ("WORKDAY", "DIATRABALHO", NONE),
    ("WORKDAY.INTL", "DIATRABALHO.INTL", XLFN),
    ("YEAR", "ANO", NONE),
    ("YEARFRAC", "FRAÇÃOANO", NONE),
    // Informação
    ("ERROR.TYPE", "TIPO.ERRO", NONE),
    ("ISBLANK", "ÉCÉL.VAZIA", NONE),
    ("ISERR", "ÉERRO", NONE),
    ("ISERROR", "ÉERROS", NONE),
    ("ISEVEN", "ÉPAR", NONE),
    ("ISFORMULA", "ÉFÓRMULA", XLFN),
    ("ISLOGICAL", "ÉLÓGICO", NONE),
    ("ISNA", "É.NÃO.DISP", NONE),
    ("ISNONTEXT", "É.NÃO.TEXTO", NONE),
    ("ISNUMBER", "ÉNÚM", NONE),
    ("ISODD", "ÉIMPAR", NONE),
    ("ISREF", "ÉREF", NONE),
    ("ISTEXT", "ÉTEXTO", NONE),
    ("N", "N", NONE),
    ("NA", "NÃO.DISP", NONE),
    ("TYPE", "TIPO", NONE),
    // Financeiro
    ("EFFECT", "EFETIVA", NONE),
    ("FV", "VF", NONE),
    ("IPMT", "IPGTO", NONE),
    ("IRR", "TIR", NONE),
    ("NOMINAL", "NOMINAL", NONE),
    ("NPER", "NPER", NONE),
    ("NPV", "VPL", NONE),
    ("PMT", "PGTO", NONE),
    ("PPMT", "PPGTO", NONE),
    ("PV", "VP", NONE),
    ("RATE", "TAXA", NONE),
    ("SLN", "DPD", NONE),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_round_trip() {
        let mut en = std::collections::HashSet::new();
        let mut pt = std::collections::HashSet::new();
        for (e, p, _) in FUNCTIONS {
            assert!(en.insert(*e), "inglês repetido: {e}");
            assert!(pt.insert(p.to_uppercase()), "português repetido: {p}");
            assert_eq!(Locale::PtBr.function_to_en(p), Some(*e));
            assert_eq!(Locale::En.function_from_en(e), Some(*e));
        }
        assert_eq!(Locale::PtBr.function_to_en("procv"), Some("VLOOKUP"));
        assert_eq!(Locale::En.function_to_en("_xlfn.XLOOKUP"), Some("XLOOKUP"));
        assert_eq!(file_prefix("XLOOKUP"), "_xlfn.");
        assert_eq!(file_prefix("VLOOKUP"), "");
        assert_eq!(Locale::PtBr.parse_bool("verdadeiro"), Some(true));
    }

    /// Spec 45, R16 e R17: nomes das funções de matriz dinâmica nas três
    /// formas (arquivo, inglês, português com e sem acento).
    #[test]
    fn dynamic_array_names_round_trip() {
        let cases = [
            ("FILTER", "FILTRO", "_xlfn._xlws."),
            ("UNIQUE", "ÚNICO", "_xlfn."),
            ("SORT", "CLASSIFICAR", "_xlfn._xlws."),
            ("SORTBY", "CLASSIFICARPOR", "_xlfn."),
            ("SEQUENCE", "SEQUÊNCIA", "_xlfn."),
            ("ANCHORARRAY", "ANCHORARRAY", "_xlfn."),
        ];
        for (en, pt, prefix) in cases {
            assert_eq!(file_prefix(en), prefix, "{en}");
            assert_eq!(Locale::En.function_from_en(en), Some(en));
            assert_eq!(Locale::PtBr.function_from_en(en), Some(pt));
            assert_eq!(Locale::PtBr.function_to_en(pt), Some(en));
            assert_eq!(Locale::PtBr.function_to_en(&pt.to_lowercase()), Some(en));
            assert_eq!(
                Locale::En.function_to_en(&format!("{prefix}{en}")),
                Some(en)
            );
            let low = format!("{prefix}{en}").to_lowercase();
            assert_eq!(Locale::En.function_to_en(&low), Some(en));
            assert_eq!(
                Locale::PtBr.function_to_en(&format!("{prefix}{pt}")),
                Some(en)
            );
        }
        assert_eq!(
            Locale::En.function_to_en("_xlws._xlfn.FILTER"),
            Some("FILTER")
        );
        assert_eq!(Locale::PtBr.function_to_en("UNICO"), Some("UNIQUE"));
        assert_eq!(Locale::PtBr.function_to_en("sequencia"), Some("SEQUENCE"));
        // Sem acento só onde não há outra função com o mesmo nome.
        assert_eq!(Locale::PtBr.function_to_en("MEDIA"), Some("AVERAGE"));
        assert_eq!(Locale::PtBr.function_to_en("POTENCIA"), Some("POWER"));
    }
}
