/// Empareja dos listas y devuelve los índices que se corresponden uno a uno.
///
/// Busca la parte común más larga; entre dos coincidencias, si hay el mismo
/// número de elementos a cada lado, los empareja en orden. Los añadidos y
/// borrados quedan fuera.
pub fn parejas<T>(a: &[T], b: &[T], igual: impl Fn(&T, &T) -> bool) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    let mut largo = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            largo[i][j] = if igual(&a[i], &b[j]) {
                largo[i + 1][j + 1] + 1
            } else {
                largo[i + 1][j].max(largo[i][j + 1])
            };
        }
    }
    let mut salida = Vec::new();
    let (mut i, mut j, mut i0, mut j0) = (0, 0, 0, 0);
    loop {
        let fin = i == n || j == m;
        if fin || igual(&a[i], &b[j]) {
            let (hasta_i, hasta_j) = if fin { (n, m) } else { (i, j) };
            if hasta_i - i0 == hasta_j - j0 {
                salida.extend((i0..hasta_i).zip(j0..hasta_j));
            }
            if fin {
                return salida;
            }
            salida.push((i, j));
            i += 1;
            j += 1;
            (i0, j0) = (i, j);
        } else if largo[i + 1][j] >= largo[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// Única diferencia entre dos palabras parecidas: `modemo`, `moderno` → (`m`, `rn`).
///
/// Si faltan o sobran letras, incluye la vecina para tener algo que buscar.
pub fn cambio_de_letras(leida: &str, correcta: &str) -> Option<(String, String)> {
    let (a, b): (Vec<char>, Vec<char>) = (leida.chars().collect(), correcta.chars().collect());
    let mut inicio = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let maximo = a.len().min(b.len()) - inicio;
    let final_ = a.iter().rev().zip(b.iter().rev()).take(maximo).take_while(|(x, y)| x == y).count();
    if a.len() - final_ == inicio || b.len() - final_ == inicio {
        inicio = inicio.checked_sub(1)?;
    }
    let (x, y) = (&a[inicio..a.len() - final_], &b[inicio..b.len() - final_]);
    (x.len() <= 3 && y.len() <= 3).then(|| (x.iter().collect(), y.iter().collect()))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn empareja_solo_lo_comparable() {
        let igual = |a: &&str, b: &&str| a == b;
        assert_eq!(parejas(&["el", "nino", "come"], &["el", "niño", "come"], igual), [(0, 0), (1, 1), (2, 2)]);
        // Una palabra partida en dos no tiene pareja.
        assert_eq!(parejas(&["el", "niñocome", "pan"], &["el", "niño", "come", "pan"], igual), [(0, 0), (2, 3)]);
        assert_eq!(parejas(&["x"], &[], igual), []);
    }

    #[test]
    fn aisla_el_cambio() {
        let c = |a, b| cambio_de_letras(a, b).map(|(a, b)| format!("{a}>{b}"));
        assert_eq!(c("modemo", "moderno").as_deref(), Some("m>rn"));
        assert_eq!(c("espana", "españa").as_deref(), Some("n>ñ"));
        assert_eq!(c("cuata", "cuarta").as_deref(), Some("a>ar"));
        assert_eq!(c("perro", "gatos"), None);
    }
}
