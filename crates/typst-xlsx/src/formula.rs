//! Validate the local A1 expression subset before writing `SpreadsheetML`.

use std::collections::HashSet;

const FUNCTIONS: &str = "
        ABS AND AVERAGE AVERAGEIF AVERAGEIFS CEILING CHAR CHOOSE CLEAN CODE
        COLUMN COLUMNS CONCAT CONCATENATE COUNT COUNTA COUNTBLANK COUNTIF
        COUNTIFS DATE DATEDIF DATEVALUE DAY DAYS EDATE EOMONTH EXACT EXP FALSE
        FIND FLOOR HLOOKUP HOUR IF IFERROR IFNA IFS INDEX INT ISBLANK ISERROR
        ISNA ISNUMBER ISTEXT LARGE LEFT LEN LN LOG LOG10 LOWER MATCH MAX MAXIFS
        MEDIAN MID MIN MINIFS MINUTE MOD MONTH NETWORKDAYS NOT NOW OR PI POWER
        PRODUCT PROPER RANK REPLACE REPT RIGHT ROUND ROUNDDOWN ROUNDUP ROW ROWS
        SEARCH SECOND SIGN SMALL SQRT STDEV STDEV.P STDEV.S SUBSTITUTE SUBTOTAL
        SUM SUMIF SUMIFS SUMPRODUCT SWITCH TEXT TEXTJOIN TIME TODAY TRIM TRUE
        TRUNC UPPER VALUE VLOOKUP WEEKDAY WEEKNUM WORKDAY XLOOKUP XMATCH YEAR
    ";

pub(super) fn validate<'a>(
    input: &'a str,
    sheets: &HashSet<String>,
) -> Result<&'a str, String> {
    let input = input.trim();
    let expr = input.strip_prefix('=').unwrap_or(input).trim();
    if expr.is_empty() || expr.starts_with('=') || expr.encode_utf16().count() > 8192 {
        return Err("expected a nonempty formula of at most 8192 characters".into());
    }
    if expr.contains(['[', ']', '|', '\\', '{', '}', '\u{fffe}', '\u{ffff}'])
        || expr.chars().any(char::is_control)
    {
        return Err("external references or unsupported formula syntax".into());
    }
    let mut parser = Parser { rest: expr, sheets };
    parser.expression(0)?;
    if !parser.rest.is_empty() {
        return Err("unexpected token after formula".into());
    }
    Ok(expr)
}

struct Parser<'a> {
    rest: &'a str,
    sheets: &'a HashSet<String>,
}

impl Parser<'_> {
    fn take(&mut self, token: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            return true;
        }
        false
    }

    fn spaces(&mut self) {
        self.rest = self.rest.trim_start_matches(' ');
    }

    // Precedence is immaterial for validation. Consume operator chains
    // iteratively and recurse only for grouped expressions and calls.
    fn expression(&mut self, depth: usize) -> Result<(), String> {
        if depth > 64 {
            return Err("formula nesting exceeds 64 levels".into());
        }
        loop {
            self.spaces();
            while self.take("+") || self.take("-") {
                self.spaces();
            }
            self.atom(depth)?;
            self.spaces();
            while self.take("%") {
                self.spaces();
            }
            if !["<>", "<=", ">=", "+", "-", "*", "/", "^", "&", "=", "<", ">"]
                .iter()
                .any(|op| self.take(op))
            {
                return Ok(());
            }
        }
    }

    fn quoted(&mut self, delimiter: &str) -> Result<String, String> {
        let mut value = String::new();
        loop {
            let Some((part, rest)) = self.rest.split_once(delimiter) else {
                return Err("unclosed formula quote".into());
            };
            value.push_str(part);
            self.rest = rest;
            if !self.take(delimiter) {
                return Ok(value);
            }
            value.push_str(delimiter);
        }
    }

    fn atom(&mut self, depth: usize) -> Result<(), String> {
        if self.take("(") {
            self.expression(depth + 1)?;
            if !self.take(")") {
                return Err("missing closing parenthesis".into());
            }
            return Ok(());
        }
        if self.take("\"") {
            return self.quoted("\"").map(drop);
        }
        if self.take("'") {
            let sheet = self.quoted("'")?;
            if !self.take("!") {
                return Err("expected ! after worksheet name".into());
            }
            return self.reference(Some(&sheet));
        }

        let start = self.rest;
        self.rest = start
            .trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '.');
        let word = &start[..start.len() - self.rest.len()];
        if !word.is_empty() && self.take("!") {
            return self.reference(Some(word));
        }
        if !word.is_empty() && self.take("(") {
            return self.function(word, depth);
        }
        if word.eq_ignore_ascii_case("TRUE") || word.eq_ignore_ascii_case("FALSE") {
            return Ok(());
        }
        self.rest = start;
        if start.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            self.rest = start.trim_start_matches(|c: char| c.is_ascii_digit());
            if self.take(".") {
                self.rest = self.rest.trim_start_matches(|c: char| c.is_ascii_digit());
            }
            if self.take("e") || self.take("E") {
                if !self.take("-") {
                    self.take("+");
                }
                self.rest = self.rest.trim_start_matches(|c: char| c.is_ascii_digit());
            }
            if !start[..start.len() - self.rest.len()]
                .parse::<f64>()
                .is_ok_and(f64::is_finite)
            {
                return Err("invalid formula number".into());
            }
            return Ok(());
        }
        self.reference(None)
    }

    fn function(&mut self, name: &str, depth: usize) -> Result<(), String> {
        if !FUNCTIONS.split_whitespace().any(|s| s.eq_ignore_ascii_case(name)) {
            return Err(format!("unsupported formula function `{name}`"));
        }
        self.spaces();
        let mut n = 0;
        if !self.take(")") {
            loop {
                self.expression(depth + 1)?;
                n += 1;
                if self.take(")") {
                    break;
                }
                if !self.take(",") {
                    return Err("expected comma or closing parenthesis".into());
                }
            }
        }
        let range = match name.to_ascii_uppercase().as_str() {
            "TRUE" | "FALSE" | "NOW" | "TODAY" | "PI" => 0..=0,
            "ROW" | "COLUMN" => 0..=1,
            "IF" | "SUMIF" | "AVERAGEIF" | "MATCH" => 2..=3,
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "IFERROR" | "IFNA" | "COUNTIF"
            | "POWER" | "MOD" => 2..=2,
            "DATE" | "TIME" | "MID" | "DATEDIF" => 3..=3,
            "ABS" | "SQRT" | "LEN" | "LOWER" | "UPPER" | "NOT" | "INT" => 1..=1,
            "VLOOKUP" | "HLOOKUP" => 3..=4,
            "XLOOKUP" => 3..=6,
            _ => 1..=255,
        };
        if !range.contains(&n) {
            return Err(format!("invalid argument count for `{name}`"));
        }
        Ok(())
    }

    fn reference(&mut self, sheet: Option<&str>) -> Result<(), String> {
        if let Some(sheet) = sheet
            && !self.sheets.contains(&sheet.to_lowercase())
        {
            return Err(format!("unknown worksheet `{sheet}`"));
        }
        let has_row = self.address()?;
        self.spaces();
        if self.take(":") {
            self.spaces();
            if self.address()? != has_row {
                return Err("mixed cell and column range".into());
            }
        } else if !has_row {
            return Err("expected an A1 cell reference".into());
        }
        Ok(())
    }

    fn address(&mut self) -> Result<bool, String> {
        self.take("$");
        let mut col = 0_u32;
        while let Some(&b) =
            self.rest.as_bytes().first().filter(|b| b.is_ascii_alphabetic())
        {
            col = col * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1);
            if col > (1 << 14) {
                return Err("formula column exceeds XFD".into());
            }
            self.rest = &self.rest[1..];
        }
        if col == 0 {
            return Err("expected a formula operand".into());
        }
        let absolute = self.take("$");
        let start = self.rest;
        self.rest = start.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &start[..start.len() - self.rest.len()];
        if digits.is_empty() && !absolute {
            return Ok(false);
        }
        if !matches!(digits.parse::<u32>(), Ok(1..=0x0010_0000)) {
            return Err("formula row outside 1..1048576".into());
        }
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_boundaries() {
        let names = HashSet::from(["销售明细".into(), "data".into(), "a'b".into()]);
        let formula_text = |s: &'static str| validate(s, &names);
        assert_eq!(
            formula_text(" = SUM('销售明细'!D2:D4) ").unwrap(),
            "SUM('销售明细'!D2:D4)"
        );
        assert!(formula_text(r#"IF(A1>1,"(test)","")"#).is_ok());
        for expr in [
            "SUM(data!$A$1:$B$5)",
            "SUM(A:A)",
            "1e-4+(-5)*2%",
            "IF(TRUE,1,2)",
            "'a''b'!XFD1048576",
            r#"IF(A1<=2,"a""b","")"#,
        ] {
            assert!(formula_text(expr).is_ok(), "{expr}");
        }
        for unsupported in [
            "B1+",
            "A0",
            "XFE1",
            "XFD1048577",
            "Unknown!A1",
            "SUM(A1,,A2)",
            "1 2",
            "IF(1)",
            "SUM(())",
            "A1:B",
            "SUM(A1)B2",
            "A1= =2",
            "=",
            "==B1",
            "SUM(A1",
            "A1)",
            "[book.xlsx]Data!B1",
            "webservice (\"https://example.com\")",
            "A1+_xlfn.IMAGE(B1)",
        ] {
            assert!(formula_text(unsupported).is_err(), "{unsupported}");
        }
    }
}
