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
        let up = up
            .strip_prefix("_XLFN.")
            .or_else(|| up.strip_prefix("_XLWS."))
            .unwrap_or(&up);
        match self {
            Locale::En => tables().en.get(up).map(|&i| FUNCTIONS[i].0),
            Locale::PtBr => tables().pt.get(up).map(|&i| FUNCTIONS[i].0),
        }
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

/// `_xlfn.` que o arquivo exige antes das funções do Excel 2010 em diante.
pub fn needs_xlfn(en: &str) -> bool {
    tables().en.get(en).is_some_and(|&i| FUNCTIONS[i].2)
}

/// Funções conhecidas pelo idioma (calculadas ou não pelo Papeo).
pub fn is_known_function(en: &str) -> bool {
    tables().en.contains_key(en)
}

struct Tables {
    en: HashMap<&'static str, usize>,
    pt: HashMap<String, usize>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut en = HashMap::new();
        let mut pt = HashMap::new();
        for (i, (e, p, _)) in FUNCTIONS.iter().enumerate() {
            en.insert(*e, i);
            pt.insert(p.to_uppercase(), i);
        }
        Tables { en, pt }
    })
}

/// (inglês, português do Brasil, exige `_xlfn.` no arquivo).
/// Nomes em português conferidos de memória; a conferência contra um Excel
/// pt-BR está pendente (spec 35, anexo A).
pub const FUNCTIONS: &[(&str, &str, bool)] = &[
    // Matemática e trigonometria
    ("ABS", "ABS", false),
    ("ACOS", "ACOS", false),
    ("ACOSH", "ACOSH", false),
    ("AGGREGATE", "AGREGAR", true),
    ("ASIN", "ASEN", false),
    ("ASINH", "ASENH", false),
    ("ATAN", "ATAN", false),
    ("ATAN2", "ATAN2", false),
    ("ATANH", "ATANH", false),
    ("CEILING", "TETO", false),
    ("CEILING.MATH", "TETO.MAT", true),
    ("COMBIN", "COMBIN", false),
    ("COS", "COS", false),
    ("COSH", "COSH", false),
    ("DEGREES", "GRAUS", false),
    ("EVEN", "PAR", false),
    ("EXP", "EXP", false),
    ("FACT", "FATORIAL", false),
    ("FLOOR", "ARREDMULTB", false),
    ("FLOOR.MATH", "ARREDMULTB.MAT", true),
    ("GCD", "MDC", false),
    ("INT", "INT", false),
    ("LCM", "MMC", false),
    ("LN", "LN", false),
    ("LOG", "LOG", false),
    ("LOG10", "LOG10", false),
    ("MOD", "MOD", false),
    ("MROUND", "MARRED", false),
    ("ODD", "ÍMPAR", false),
    ("PI", "PI", false),
    ("POWER", "POTÊNCIA", false),
    ("PRODUCT", "MULT", false),
    ("QUOTIENT", "QUOCIENTE", false),
    ("RADIANS", "RADIANOS", false),
    ("RAND", "ALEATÓRIO", false),
    ("RANDBETWEEN", "ALEATÓRIOENTRE", false),
    ("ROUND", "ARRED", false),
    ("ROUNDDOWN", "ARREDONDAR.PARA.BAIXO", false),
    ("ROUNDUP", "ARREDONDAR.PARA.CIMA", false),
    ("SIGN", "SINAL", false),
    ("SIN", "SEN", false),
    ("SINH", "SENH", false),
    ("SQRT", "RAIZ", false),
    ("SUBTOTAL", "SUBTOTAL", false),
    ("SUM", "SOMA", false),
    ("SUMIF", "SOMASE", false),
    ("SUMIFS", "SOMASES", false),
    ("SUMPRODUCT", "SOMARPRODUTO", false),
    ("SUMSQ", "SOMAQUAD", false),
    ("TAN", "TAN", false),
    ("TANH", "TANH", false),
    ("TRUNC", "TRUNCAR", false),
    // Estatística
    ("AVERAGE", "MÉDIA", false),
    ("AVERAGEA", "MÉDIAA", false),
    ("AVERAGEIF", "MÉDIASE", false),
    ("AVERAGEIFS", "MÉDIASES", false),
    ("CORREL", "CORREL", false),
    ("COUNT", "CONT.NÚM", false),
    ("COUNTA", "CONT.VALORES", false),
    ("COUNTBLANK", "CONTAR.VAZIO", false),
    ("COUNTIF", "CONT.SE", false),
    ("COUNTIFS", "CONT.SES", false),
    ("LARGE", "MAIOR", false),
    ("MAX", "MÁXIMO", false),
    ("MAXA", "MÁXIMOA", false),
    ("MAXIFS", "MÁXIMOSES", true),
    ("MEDIAN", "MED", false),
    ("MIN", "MÍNIMO", false),
    ("MINA", "MÍNIMOA", false),
    ("MINIFS", "MÍNIMOSES", true),
    ("MODE", "MODO", false),
    ("MODE.SNGL", "MODO.ÚNICO", true),
    ("PERCENTILE", "PERCENTIL", false),
    ("PERCENTILE.INC", "PERCENTIL.INC", true),
    ("QUARTILE", "QUARTIL", false),
    ("QUARTILE.INC", "QUARTIL.INC", true),
    ("RANK", "ORDEM", false),
    ("RANK.EQ", "ORDEM.EQ", true),
    ("SMALL", "MENOR", false),
    ("STDEV", "DESVPAD", false),
    ("STDEV.P", "DESVPAD.P", true),
    ("STDEV.S", "DESVPAD.A", true),
    ("STDEVP", "DESVPADP", false),
    ("VAR", "VAR", false),
    ("VAR.P", "VAR.P", true),
    ("VAR.S", "VAR.A", true),
    ("VARP", "VARP", false),
    // Lógica
    ("AND", "E", false),
    ("FALSE", "FALSO", false),
    ("IF", "SE", false),
    ("IFERROR", "SEERRO", false),
    ("IFNA", "SENÃODISP", true),
    ("IFS", "SES", true),
    ("NOT", "NÃO", false),
    ("OR", "OU", false),
    ("SWITCH", "PARÂMETRO", true),
    ("TRUE", "VERDADEIRO", false),
    ("XOR", "XOU", true),
    // Procura e referência
    ("ADDRESS", "ENDEREÇO", false),
    ("CHOOSE", "ESCOLHER", false),
    ("COLUMN", "COL", false),
    ("COLUMNS", "COLS", false),
    ("HLOOKUP", "PROCH", false),
    ("INDEX", "ÍNDICE", false),
    ("INDIRECT", "INDIRETO", false),
    ("LOOKUP", "PROC", false),
    ("MATCH", "CORRESP", false),
    ("OFFSET", "DESLOC", false),
    ("ROW", "LIN", false),
    ("ROWS", "LINS", false),
    ("TRANSPOSE", "TRANSPOR", false),
    ("VLOOKUP", "PROCV", false),
    ("XLOOKUP", "PROCX", true),
    ("XMATCH", "CORRESPX", true),
    // Texto
    ("CHAR", "CARACT", false),
    ("CLEAN", "TIRAR", false),
    ("CODE", "CÓDIGO", false),
    ("CONCAT", "CONCAT", true),
    ("CONCATENATE", "CONCATENAR", false),
    ("DOLLAR", "MOEDA", false),
    ("EXACT", "EXATO", false),
    ("FIND", "PROCURAR", false),
    ("FIXED", "DEF.NÚM.DEC", false),
    ("LEFT", "ESQUERDA", false),
    ("LEN", "NÚM.CARACT", false),
    ("LOWER", "MINÚSCULA", false),
    ("MID", "EXT.TEXTO", false),
    ("NUMBERVALUE", "VALORNUMÉRICO", true),
    ("PROPER", "PRI.MAIÚSCULA", false),
    ("REPLACE", "MUDAR", false),
    ("REPT", "REPT", false),
    ("RIGHT", "DIREITA", false),
    ("SEARCH", "LOCALIZAR", false),
    ("SUBSTITUTE", "SUBSTITUIR", false),
    ("T", "T", false),
    ("TEXT", "TEXTO", false),
    ("TEXTAFTER", "TEXTODEPOIS", true),
    ("TEXTBEFORE", "TEXTOANTES", true),
    ("TEXTJOIN", "UNIRTEXTO", true),
    ("TRIM", "ARRUMAR", false),
    ("UNICHAR", "CARACTUNICODE", true),
    ("UNICODE", "UNICODE", true),
    ("UPPER", "MAIÚSCULA", false),
    ("VALUE", "VALOR", false),
    // Data e hora
    ("DATE", "DATA", false),
    ("DATEDIF", "DATADIF", false),
    ("DATEVALUE", "DATA.VALOR", false),
    ("DAY", "DIA", false),
    ("DAYS", "DIAS", true),
    ("DAYS360", "DIAS360", false),
    ("EDATE", "DATAM", false),
    ("EOMONTH", "FIMMÊS", false),
    ("HOUR", "HORA", false),
    ("ISOWEEKNUM", "NÚMSEMANAISO", true),
    ("MINUTE", "MINUTO", false),
    ("MONTH", "MÊS", false),
    ("NETWORKDAYS", "DIATRABALHOTOTAL", false),
    ("NETWORKDAYS.INTL", "DIATRABALHOTOTAL.INTL", true),
    ("NOW", "AGORA", false),
    ("SECOND", "SEGUNDO", false),
    ("TIME", "TEMPO", false),
    ("TIMEVALUE", "VALOR.TEMPO", false),
    ("TODAY", "HOJE", false),
    ("WEEKDAY", "DIA.DA.SEMANA", false),
    ("WEEKNUM", "NÚMSEMANA", false),
    ("WORKDAY", "DIATRABALHO", false),
    ("WORKDAY.INTL", "DIATRABALHO.INTL", true),
    ("YEAR", "ANO", false),
    ("YEARFRAC", "FRAÇÃOANO", false),
    // Informação
    ("ERROR.TYPE", "TIPO.ERRO", false),
    ("ISBLANK", "ÉCÉL.VAZIA", false),
    ("ISERR", "ÉERRO", false),
    ("ISERROR", "ÉERROS", false),
    ("ISEVEN", "ÉPAR", false),
    ("ISFORMULA", "ÉFÓRMULA", true),
    ("ISLOGICAL", "ÉLÓGICO", false),
    ("ISNA", "É.NÃO.DISP", false),
    ("ISNONTEXT", "É.NÃO.TEXTO", false),
    ("ISNUMBER", "ÉNÚM", false),
    ("ISODD", "ÉIMPAR", false),
    ("ISREF", "ÉREF", false),
    ("ISTEXT", "ÉTEXTO", false),
    ("N", "N", false),
    ("NA", "NÃO.DISP", false),
    ("TYPE", "TIPO", false),
    // Financeiro
    ("EFFECT", "EFETIVA", false),
    ("FV", "VF", false),
    ("IPMT", "IPGTO", false),
    ("IRR", "TIR", false),
    ("NOMINAL", "NOMINAL", false),
    ("NPER", "NPER", false),
    ("NPV", "VPL", false),
    ("PMT", "PGTO", false),
    ("PPMT", "PPGTO", false),
    ("PV", "VP", false),
    ("RATE", "TAXA", false),
    ("SLN", "DPD", false),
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
        assert!(needs_xlfn("XLOOKUP") && !needs_xlfn("VLOOKUP"));
        assert_eq!(Locale::PtBr.parse_bool("verdadeiro"), Some(true));
    }
}
