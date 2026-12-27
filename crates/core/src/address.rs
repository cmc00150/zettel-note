//! Direcciones Folgezettel: números y letras alternos (`21`, `21a`, `21a3`).
//! Una ficha nueva se archiva detrás de la que continúa sin renumerar nada.

use std::cmp::Ordering;

/// Dirección de una continuación de `parent` dadas las hermanas que ya existen.
pub fn child<'a>(parent: &str, taken: impl IntoIterator<Item = &'a str>) -> String {
    let letters = parent.ends_with(|c: char| c.is_ascii_digit());
    let last = taken
        .into_iter()
        .filter_map(|a| a.strip_prefix(parent))
        .filter_map(|tail| if letters { from_letters(tail) } else { tail.parse().ok() })
        .max()
        .unwrap_or(0);
    let next = last + 1;
    if letters { format!("{parent}{}", to_letters(next)) } else { format!("{parent}{next}") }
}

/// Empieza por número y solo lleva cifras y letras minúsculas.
pub fn valid(a: &str) -> bool {
    a.len() <= 64 && a.starts_with(|c: char| c.is_ascii_digit()) && a.bytes().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
}

/// Orden de archivo: compara por tramos, de modo que `9 < 10` y `21a < 21a1 < 21b < 22`.
pub fn cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (segments(a), segments(b));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) => return x.cmp(&y),
        }
    }
}

fn segments(s: &str) -> impl Iterator<Item = u64> + '_ {
    let mut rest = s;
    std::iter::from_fn(move || {
        let digit = rest.chars().next()?.is_ascii_digit();
        let end = rest.find(|c: char| c.is_ascii_digit() != digit).unwrap_or(rest.len());
        let (head, tail) = rest.split_at(end);
        rest = tail;
        Some(if digit { head.parse().ok() } else { from_letters(head) }.unwrap_or(u64::MAX))
    })
}

fn to_letters(mut n: u64) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(b'a' + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

fn from_letters(s: &str) -> Option<u64> {
    if s.is_empty() { return None; }
    s.bytes().try_fold(0u64, |n, c| {
        c.is_ascii_lowercase().then(|| n.checked_mul(26)?.checked_add((c - b'a') as u64 + 1))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continues_a_thread_without_renumbering() {
        assert_eq!(child("21", []), "21a");
        assert_eq!(child("21", ["21a", "21b", "21a4", "210"]), "21c");
        assert_eq!(child("21a", ["21a", "21a9"]), "21a10");
        assert_eq!(child("3", ["3z"]), "3aa");
    }

    #[test]
    fn files_in_drawer_order() {
        let mut v = vec!["22", "21b", "21a10", "9", "21a2", "21", "21a", "21aa"];
        v.sort_by(|a, b| cmp(a, b));
        assert_eq!(v, ["9", "21", "21a", "21a2", "21a10", "21b", "21aa", "22"]);
    }
}
