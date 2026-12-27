//! Enlaces `[[Título]]` dentro del texto de una ficha.

/// Títulos enlazados, sin repetir y en orden de aparición.
pub fn links(body: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("]]") else { break };
        // `[[a [[b]]` enlaza a «b»: manda la última apertura.
        let title = rest[..end].rsplit("[[").next().unwrap().trim();
        if !title.is_empty() && !title.contains('\n') && !out.contains(&title) {
            out.push(title);
        }
        rest = &rest[end + 2..];
    }
    out
}

/// Cambia el destino de los enlaces al renombrar una ficha.
pub fn retarget(body: &str, old: &str, new: &str) -> String {
    let key = fold(old);
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        let Some(len) = rest[start + 2..].find("]]") else { break };
        let end = start + 2 + len;
        let inner = &rest[start + 2..end];
        let from = start + 2 + inner.rfind("[[").map_or(0, |i| i + 2);
        out.push_str(&rest[..from]);
        out.push_str(if fold(&rest[from..end]) == key { new } else { &rest[from..end] });
        out.push_str("]]");
        rest = &rest[end + 2..];
    }
    out + rest
}

/// Clave de comparación: sin mayúsculas, tildes ni espacios sobrantes.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() { out.push(' '); }
        out.extend(word.chars().flat_map(char::to_lowercase).map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ç' => 'c',
            c => c,
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_links() {
        assert_eq!(links("ver [[Memoria]] y [[ Índice ]], otra vez [[Memoria]]"), ["Memoria", "Índice"]);
        assert_eq!(links("[[sin cerrar"), Vec::<&str>::new());
        assert_eq!(links("[[]] [[a [[b]]"), ["b"]);
    }

    #[test]
    fn renaming_keeps_links_alive() {
        assert_eq!(retarget("[[memoría]] y [[Otra]] [[x", "Memoria", "Olvido"), "[[Olvido]] y [[Otra]] [[x");
    }

    #[test]
    fn enye_is_its_own_letter() {
        assert_eq!(fold("  Años   ÚTILES "), "años utiles");
    }
}
