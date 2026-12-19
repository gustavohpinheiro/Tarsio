//! `versions`/`preferred_version` usam o índice de busca: com um catálogo grande não varrem as linhas.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use iptv_ffi::{Engine, FavoriteRef, MediaKind, SecretStore};

#[derive(Default)]
struct Vault(Mutex<HashMap<String, String>>);

impl SecretStore for Vault {
    fn set(&self, key: String, secret: String) -> bool {
        self.0.lock().unwrap().insert(key, secret);
        true
    }
    fn get(&self, key: String) -> Option<String> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn delete(&self, key: String) -> bool {
        self.0.lock().unwrap().remove(&key).is_some()
    }
}

/// `total` filmes sintéticos (título e ano únicos) mais o filme alvo, em `host`.
fn big_list(host: &str, total: usize) -> String {
    let mut out = String::from("#EXTM3U\n");
    for n in 0..total {
        out.push_str(&format!("#EXTINF:-1 group-title=\"Cat{}\",Filme Sintetico {n} ({})\nhttp://{host}/movie/u/p/{n}.mp4\n", n % 40, 1950 + n % 70));
    }
    out.push_str(&format!("#EXTINF:-1 group-title=\"Cat1\",Alvo Raro (2011) HD\nhttp://{host}/movie/u/p/alvo.mp4\n"));
    out
}

#[test]
fn versoes_de_filme_num_catalogo_grande_usam_o_indice() {
    // 186 mil na TV; 30 mil bastam para distinguir consulta indexada de varredura
    let total = if cfg!(debug_assertions) { 6_000 } else { 30_000 };
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let a = e.add_source_m3u_bytes("A".into(), big_list("a.invalid", total).into_bytes()).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), big_list("b.invalid", total).into_bytes()).unwrap();
    e.set_active_source(a.clone());
    let alvo = e.search(String::from("Alvo Raro"), 10).unwrap().movies.into_iter().next().expect("alvo na fonte ativa");
    let reference = FavoriteRef { source_id: a.clone(), kind: MediaKind::Movie, item_id: alvo.id.clone() };

    let started = Instant::now();
    let versions = e.versions(reference.clone()).unwrap();
    let preferred = e.preferred_version(reference.clone()).unwrap();
    let elapsed = started.elapsed();

    assert_eq!(versions.len(), 2, "uma versão por lista, e só o alvo");
    let sources: Vec<&str> = versions.iter().map(|v| v.source_id.as_str()).collect();
    assert_eq!(sources, [a.as_str(), b.as_str()], "ordem das fontes e do provedor");
    assert!(versions.iter().all(|v| v.title.starts_with("Alvo Raro")));
    assert!(preferred.is_none(), "sem escolha gravada");
    e.choose_version(FavoriteRef { source_id: b.clone(), kind: MediaKind::Movie, item_id: versions[1].id.clone() }).unwrap();
    assert_eq!(e.preferred_version(reference).unwrap().unwrap().source_id, b);
    // orçamento só em release: a varredura antiga lia 2 x 30 mil linhas por chamada
    assert!(cfg!(debug_assertions) || elapsed.as_millis() < 150, "versions + preferred_version levaram {elapsed:?}");
}
