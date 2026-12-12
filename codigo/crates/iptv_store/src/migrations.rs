//! Migrações sequenciais controladas por `PRAGMA user_version`.
//!
//! Cada entrada de [`MIGRATIONS`] leva o esquema da versão `i` para `i + 1`. Nunca edite uma
//! migração já publicada: acrescente uma nova ao final.

use rusqlite::Connection;

use crate::error::StoreError;

/// Migração 1: fontes e catálogo versionado por `generation`.
const V1_CATALOGO: &str = "
CREATE TABLE sources (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    kind          TEXT NOT NULL,
    url           TEXT NOT NULL,
    username      TEXT,
    secret_ref    TEXT,           -- chave no cofre; a senha NUNCA é gravada aqui
    user_agent    TEXT,
    refresh_hours INTEGER,
    generation    INTEGER NOT NULL DEFAULT 0,
    last_refresh  INTEGER         -- instante Unix (UTC) da última atualização
);

CREATE TABLE categories (
    source_id  TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    id         TEXT NOT NULL,
    name       TEXT NOT NULL,
    renamed    TEXT,              -- nome escolhido pelo usuário (prevalece sobre `name`)
    sort_order INTEGER NOT NULL DEFAULT 0,
    hidden     INTEGER NOT NULL DEFAULT 0,
    locked     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source_id, kind, id)
) WITHOUT ROWID;

CREATE TABLE channels (
    source_id   TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation  INTEGER NOT NULL,
    id          TEXT NOT NULL,
    position    INTEGER NOT NULL,
    name        TEXT NOT NULL,
    number      INTEGER,
    logo        TEXT,
    grp         TEXT,
    category_id TEXT,
    tvg_id      TEXT,
    tvg_name    TEXT,
    tvg_shift   REAL,
    url         TEXT NOT NULL,
    catchup     TEXT,
    user_agent  TEXT,
    referrer    TEXT,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
CREATE INDEX idx_channels_cat ON channels (source_id, generation, category_id, position);
CREATE INDEX idx_channels_tvg ON channels (source_id, generation, tvg_id);

CREATE TABLE vod (
    source_id    TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation   INTEGER NOT NULL,
    id           TEXT NOT NULL,
    position     INTEGER NOT NULL,
    title        TEXT NOT NULL,
    cover        TEXT,
    plot         TEXT,
    year         INTEGER,
    rating       REAL,
    duration_secs INTEGER,
    container    TEXT,
    category_id  TEXT,
    url          TEXT NOT NULL,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
CREATE INDEX idx_vod_cat ON vod (source_id, generation, category_id, position);

CREATE TABLE series (
    source_id   TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation  INTEGER NOT NULL,
    id          TEXT NOT NULL,
    position    INTEGER NOT NULL,
    title       TEXT NOT NULL,
    cover       TEXT,
    plot        TEXT,
    rating      REAL,
    category_id TEXT,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
CREATE INDEX idx_series_cat ON series (source_id, generation, category_id, position);

CREATE TABLE episodes (
    source_id     TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation    INTEGER NOT NULL,
    id            TEXT NOT NULL,
    series_id     TEXT NOT NULL,
    season        INTEGER NOT NULL,
    number        INTEGER NOT NULL,
    title         TEXT NOT NULL,
    duration_secs INTEGER,
    container     TEXT,
    url           TEXT NOT NULL,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
CREATE INDEX idx_episodes_series ON episodes (source_id, generation, series_id, season, number);
";

/// Migração 2: EPG, perfis, favoritos, progresso, controle parental e configurações.
const V2_USUARIO_E_EPG: &str = "
CREATE TABLE epg_channels (
    id            TEXT PRIMARY KEY,
    display_names TEXT NOT NULL,  -- JSON: lista de nomes
    icon          TEXT
);

CREATE TABLE programmes (         -- instantes Unix em UTC (invariante I1)
    channel_id TEXT NOT NULL,
    start      INTEGER NOT NULL,
    stop       INTEGER NOT NULL,
    title      TEXT NOT NULL,
    desc       TEXT,
    category   TEXT,
    PRIMARY KEY (channel_id, start)
) WITHOUT ROWID;
CREATE INDEX idx_programmes_stop ON programmes (channel_id, stop);

CREATE TABLE profiles (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);
INSERT INTO profiles (id, name, created_at) VALUES (1, 'Padrão', 0);

-- Favoritos por perfil, pela chave natural do item (não pelo rowid): sobrevivem às trocas de geração.
CREATE TABLE favorites (
    profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    source_id  TEXT NOT NULL,
    kind       TEXT NOT NULL,
    item_key   TEXT NOT NULL,
    alt_key    TEXT,              -- chave alternativa (ex.: tvg-id) para re-vincular
    added_at   INTEGER NOT NULL,
    PRIMARY KEY (profile_id, source_id, kind, item_key)
) WITHOUT ROWID;

CREATE TABLE progress (
    profile_id    INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    source_id     TEXT NOT NULL,
    kind          TEXT NOT NULL,
    item_key      TEXT NOT NULL,
    position_secs INTEGER NOT NULL,
    duration_secs INTEGER,
    updated_at    INTEGER NOT NULL,
    PRIMARY KEY (profile_id, source_id, kind, item_key)
) WITHOUT ROWID;

CREATE TABLE parental (           -- no máximo uma linha
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    salt       BLOB NOT NULL,
    hash       BLOB NOT NULL,
    iterations INTEGER NOT NULL
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;
";

/// Migração 3: notas do IMDb (resultado do trabalho em fluxo; o catálogo guarda só a chave).
/// `rkey` = chave `título|ano` do item (preenchida na importação e, para linhas antigas,
/// na abertura do banco); `imdb_seen` guarda as chaves já processadas (para saber o que é novo).
const V3_NOTAS_IMDB: &str = "
ALTER TABLE vod ADD COLUMN rkey TEXT;
ALTER TABLE series ADD COLUMN rkey TEXT;
CREATE TABLE imdb_ratings (
    kind       TEXT NOT NULL,        -- 'm' filme, 's' série
    k          TEXT NOT NULL,        -- chave `título|ano`
    imdb_id    TEXT NOT NULL,
    rating10   INTEGER NOT NULL,     -- nota x10 (7.8 -> 78)
    votes      INTEGER NOT NULL,
    confidence INTEGER NOT NULL,
    matched_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, k)
) WITHOUT ROWID;
CREATE TABLE imdb_seen (
    kind TEXT NOT NULL,
    k    TEXT NOT NULL,
    at   INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, k)
) WITHOUT ROWID;
";

/// Lista ordenada de migrações; a versão do esquema é o tamanho do prefixo aplicado.
pub const MIGRATIONS: &[&str] = &[V1_CATALOGO, V2_USUARIO_E_EPG, V3_NOTAS_IMDB];

/// Versão mais recente do esquema.
pub const LATEST_VERSION: u32 = MIGRATIONS.len() as u32;

/// Versão atual do banco (`PRAGMA user_version`).
pub fn current_version(conn: &Connection) -> Result<u32, StoreError> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Aplica as migrações pendentes até a versão mais recente.
pub fn migrate(conn: &mut Connection) -> Result<u32, StoreError> {
    migrate_to(conn, LATEST_VERSION)
}

/// Aplica migrações até `target` (inclusive). Cada passo roda em transação própria, junto
/// com a atualização de `user_version`; uma falha deixa o banco na última versão consistente.
pub fn migrate_to(conn: &mut Connection, target: u32) -> Result<u32, StoreError> {
    let mut version = current_version(conn)?;
    if version > LATEST_VERSION {
        return Err(StoreError::SchemaTooNew {
            found: version,
            supported: LATEST_VERSION,
        });
    }
    let target = target.min(LATEST_VERSION);
    while version < target {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATIONS[version as usize])?;
        // `PRAGMA user_version` não aceita parâmetros; o valor é um inteiro nosso.
        tx.execute_batch(&format!("PRAGMA user_version = {}", version + 1))?;
        tx.commit()?;
        version += 1;
    }
    Ok(version)
}
