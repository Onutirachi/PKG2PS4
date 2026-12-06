//! Interpretação do cabeçalho `Range` (um único intervalo de bytes).

/// Resultado de interpretar `Range` contra um arquivo de `size` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeSpec {
    /// Sem Range (ou um que ignoramos, como vários intervalos): arquivo inteiro, 200.
    Full,
    /// Intervalo inclusivo [start, end], 206.
    Partial { start: u64, end: u64 },
    /// Intervalo fora do arquivo: 416.
    Unsatisfiable,
}

/// Interpreta `Range: bytes=a-b | a- | -n`. Formas que não entendemos viram `Full` (permitido pela RFC 9110).
pub fn parse_range(header: Option<&str>, size: u64) -> RangeSpec {
    let Some(value) = header else {
        return RangeSpec::Full;
    };
    let Some(spec) = value.trim().strip_prefix("bytes=") else {
        return RangeSpec::Full;
    };
    if spec.contains(',') {
        return RangeSpec::Full;
    }
    let Some((a, b)) = spec.trim().split_once('-') else {
        return RangeSpec::Full;
    };
    let (a, b) = (a.trim(), b.trim());
    let parse = |s: &str| s.parse::<u64>().ok();

    let (start, end) = match (a.is_empty(), b.is_empty()) {
        // "-n": últimos n bytes
        (true, false) => {
            let Some(n) = parse(b) else {
                return RangeSpec::Full;
            };
            if n == 0 || size == 0 {
                return RangeSpec::Unsatisfiable;
            }
            (size.saturating_sub(n), size - 1)
        }
        // "a-": do byte a até o fim
        (false, true) => {
            let Some(start) = parse(a) else {
                return RangeSpec::Full;
            };
            (start, size.saturating_sub(1))
        }
        // "a-b"
        (false, false) => {
            let (Some(start), Some(end)) = (parse(a), parse(b)) else {
                return RangeSpec::Full;
            };
            if end < start {
                return RangeSpec::Full;
            }
            (start, end.min(size.saturating_sub(1)))
        }
        (true, true) => return RangeSpec::Full,
    };
    if size == 0 || start >= size {
        return RangeSpec::Unsatisfiable;
    }
    RangeSpec::Partial { start, end }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RangeSpec::*;

    #[test]
    fn forms() {
        assert_eq!(parse_range(None, 100), Full);
        assert_eq!(
            parse_range(Some("bytes=0-9"), 100),
            Partial { start: 0, end: 9 }
        );
        assert_eq!(
            parse_range(Some("bytes=90-"), 100),
            Partial { start: 90, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=-10"), 100),
            Partial { start: 90, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=-500"), 100),
            Partial { start: 0, end: 99 }
        );
        // fim além do arquivo é cortado
        assert_eq!(
            parse_range(Some("bytes=50-1000"), 100),
            Partial { start: 50, end: 99 }
        );
    }

    #[test]
    fn unsatisfiable() {
        assert_eq!(parse_range(Some("bytes=100-"), 100), Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=100-200"), 100), Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=-0"), 100), Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=0-0"), 0), Unsatisfiable);
    }

    #[test]
    fn ignored_forms() {
        assert_eq!(parse_range(Some("bytes=0-1,5-6"), 100), Full);
        assert_eq!(parse_range(Some("items=0-1"), 100), Full);
        assert_eq!(parse_range(Some("bytes=abc"), 100), Full);
        assert_eq!(parse_range(Some("bytes=9-1"), 100), Full);
        assert_eq!(parse_range(Some("bytes=-"), 100), Full);
    }

    #[test]
    fn beyond_4gb() {
        let size = 44_210_000_000u64;
        assert_eq!(
            parse_range(Some("bytes=11010048-547880959"), size),
            Partial {
                start: 11_010_048,
                end: 547_880_959
            }
        );
        assert_eq!(
            parse_range(Some("bytes=40000000000-"), size),
            Partial {
                start: 40_000_000_000,
                end: size - 1
            }
        );
    }
}
