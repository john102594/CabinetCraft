//! Part library index: the `.cabprt` files stay the source of truth; SQLite only keeps a
//! rebuildable catalogue for search (name, categories, tags, materials, dimensions).
//!
//! The database lives in the config directory next to the material library. Deleting it loses
//! nothing: `reindex` rebuilds it from the files. Favorites, collections and thumbnails are
//! index-only annotations; `reindex` preserves them because no file carries them.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::assembly::Assembly;
use crate::design::{self, Project};

/// One catalogue row.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: String,
    /// `part` or `project`.
    pub kind: String,
    #[serde(default)]
    pub uid: String,
    pub name: String,
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    #[serde(default)]
    pub materials: Vec<String>,
    /// Modification time, seconds since the Unix epoch.
    #[serde(default)]
    pub modified: u64,
    #[serde(default)]
    pub hash: String,
    /// Cached thumbnail reference. Generated on demand; never written to the file.
    #[serde(default)]
    pub thumbnail: String,
    /// Favorite flag. Index-only annotation.
    #[serde(default)]
    pub favorite: bool,
    /// Collection label. Index-only annotation.
    #[serde(default)]
    pub collection: String,
}

impl Entry {
    /// A row from a part document.
    pub fn from_part(path: &Path, p: &Project) -> Self {
        let c = p.cabinets.first();
        Self {
            path: path_key(path),
            kind: "part".into(),
            uid: p.uid.clone(),
            name: p.name.clone(),
            client: String::new(),
            categories: p.categories.clone(),
            tags: p.tags.clone(),
            description: p.description.clone(),
            width: c.map(|c| c.width),
            height: c.map(|c| c.height),
            depth: c.map(|c| c.depth),
            materials: p.materials.iter().map(|m| m.name.clone()).collect(),
            modified: modified(path),
            hash: p.content_hash(),
            thumbnail: String::new(),
            favorite: false,
            collection: String::new(),
        }
    }

    /// A row from a project document.
    pub fn from_project(path: &Path, p: &Assembly) -> Self {
        let mut materials: Vec<String> = p
            .instances
            .iter()
            .flat_map(|i| i.snapshot.materials.iter().map(|m| m.name.clone()))
            .collect();
        materials.sort();
        materials.dedup();
        Self {
            path: path_key(path),
            kind: "project".into(),
            uid: String::new(),
            name: p.name.clone(),
            client: p.client.clone(),
            categories: Vec::new(),
            tags: Vec::new(),
            description: p.notes.clone(),
            width: None,
            height: None,
            depth: None,
            materials,
            modified: modified(path),
            hash: String::new(),
            thumbnail: String::new(),
            favorite: false,
            collection: String::new(),
        }
    }
}

fn path_key(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn modified(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// True when `entries` already has `column`. Used to migrate databases created before S28.
fn has_column(conn: &Connection, column: &str) -> Result<bool, String> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(entries)")
        .map_err(|e| format!("library: {e}"))?;
    let mut rows = stmt.query([]).map_err(|e| format!("library: {e}"))?;
    while let Some(row) = rows.next().map_err(|e| format!("library: {e}"))? {
        let name: String = row.get(1).map_err(|e| format!("library: {e}"))?;
        if name.eq_ignore_ascii_case(column) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn ensure_column(conn: &Connection, column: &str, decl: &str) -> Result<(), String> {
    if !has_column(conn, column)? {
        conn.execute_batch(&format!("ALTER TABLE entries ADD COLUMN {column} {decl}"))
            .map_err(|e| format!("library: {e}"))?;
    }
    Ok(())
}

/// Catalogue database.
pub struct Index {
    conn: Connection,
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct Stats {
    pub parts: usize,
    pub projects: usize,
    pub skipped: usize,
    pub removed: usize,
}

impl Index {
    /// Opens (and creates) the index in the config directory.
    pub fn open() -> Result<Self, String> {
        let dir =
            design::catalog::config_dir().ok_or("no config directory for the part library")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Self::open_at(&dir.join("library.sqlite"))
    }

    pub fn open_at(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("library: {e}"))?;
        // The GUI reads while a CLI reindex writes: wait instead of failing on a busy database.
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| format!("library: {e}"))?;
        conn.execute_batch("PRAGMA journal_mode=WAL;")
            .map_err(|e| format!("library: {e}"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS entries (
                path TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                uid TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL,
                client TEXT NOT NULL DEFAULT '',
                categories TEXT NOT NULL DEFAULT '',
                tags TEXT NOT NULL DEFAULT '',
                description TEXT NOT NULL DEFAULT '',
                width REAL,
                height REAL,
                depth REAL,
                materials TEXT NOT NULL DEFAULT '',
                modified INTEGER NOT NULL DEFAULT 0,
                hash TEXT NOT NULL DEFAULT '',
                thumbnail TEXT NOT NULL DEFAULT '',
                favorite INTEGER NOT NULL DEFAULT 0,
                collection TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS entries_kind ON entries(kind);
            CREATE INDEX IF NOT EXISTS entries_name ON entries(name);",
        )
        .map_err(|e| format!("library: {e}"))?;
        // Databases created before S28 lack the annotation columns; add them in place.
        ensure_column(&conn, "thumbnail", "TEXT NOT NULL DEFAULT ''")?;
        ensure_column(&conn, "favorite", "INTEGER NOT NULL DEFAULT 0")?;
        ensure_column(&conn, "collection", "TEXT NOT NULL DEFAULT ''")?;
        Ok(Index { conn })
    }

    /// Inserts or updates one row.
    pub fn upsert(&self, e: &Entry) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO entries (path, kind, uid, name, client, categories, tags, description, width, height, depth, materials, modified, hash, thumbnail, favorite, collection)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                 ON CONFLICT(path) DO UPDATE SET
                   kind=excluded.kind, uid=excluded.uid, name=excluded.name, client=excluded.client,
                   categories=excluded.categories, tags=excluded.tags, description=excluded.description,
                   width=excluded.width, height=excluded.height, depth=excluded.depth,
                   materials=excluded.materials, modified=excluded.modified, hash=excluded.hash,
                   thumbnail=excluded.thumbnail, favorite=excluded.favorite, collection=excluded.collection",
                params![
                    e.path,
                    e.kind,
                    e.uid,
                    e.name,
                    e.client,
                    list(&e.categories),
                    list(&e.tags),
                    e.description,
                    e.width,
                    e.height,
                    e.depth,
                    list(&e.materials),
                    e.modified as i64,
                    e.hash,
                    e.thumbnail,
                    e.favorite,
                    e.collection,
                ],
            )
            .map_err(|e| format!("library: {e}"))?;
        Ok(())
    }

    /// Indexes one part or project file, keeping the annotations that only live in the index
    /// (thumbnail, favorite, collection). A file that cannot be parsed leaves the row untouched.
    pub fn index_file(&self, path: &Path) -> Result<Option<Entry>, String> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let parsed = if ext == design::PART_EXT || ext == "dcraft" {
            std::fs::read_to_string(path)
                .ok()
                .and_then(|t| Project::load(&t).ok())
                .map(|p| Entry::from_part(path, &p))
        } else if ext == design::PROJECT_EXT {
            std::fs::read_to_string(path)
                .ok()
                .and_then(|t| Assembly::load(&t).ok())
                .map(|p| Entry::from_project(path, &p))
        } else {
            None
        };
        let Some(mut entry) = parsed else {
            return Ok(None);
        };
        if let Some(old) = self.entries()?.into_iter().find(|e| e.path == entry.path) {
            entry.thumbnail = old.thumbnail;
            entry.favorite = old.favorite;
            entry.collection = old.collection;
        }
        self.upsert(&entry)?;
        Ok(Some(entry))
    }

    /// Rebuilds rows for every `.cabprt` (and legacy `.dcraft`) and `.cabprj` under the roots.
    pub fn reindex(&mut self, roots: &[PathBuf]) -> Result<Stats, String> {
        let mut stats = Stats::default();
        let mut seen: Vec<String> = Vec::new();
        // Favorites, collections and thumbnails exist only in the index: keep them while the
        // file-derived columns are refreshed.
        let previous = self.entries()?;
        for root in roots {
            if !root.exists() {
                continue;
            }
            let mut files = Vec::new();
            walk(root, &mut files);
            for path in files {
                let key = path_key(&path);
                seen.push(key.clone());
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let parsed = if ext == design::PART_EXT || ext == "dcraft" {
                    std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|t| Project::load(&t).ok())
                        .map(|p| (Entry::from_part(&path, &p), true))
                } else if ext == design::PROJECT_EXT {
                    std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|t| Assembly::load(&t).ok())
                        .map(|p| (Entry::from_project(&path, &p), false))
                } else {
                    None
                };
                match parsed {
                    Some((mut entry, part)) => {
                        if let Some(old) = previous.iter().find(|e| e.path == entry.path) {
                            entry.thumbnail = old.thumbnail.clone();
                            entry.favorite = old.favorite;
                            entry.collection = old.collection.clone();
                        }
                        self.upsert(&entry)?;
                        if part {
                            stats.parts += 1;
                        } else {
                            stats.projects += 1;
                        }
                    }
                    None => stats.skipped += 1,
                }
            }
        }
        // Forget files that disappeared from the scanned roots (rows outside the roots stay).
        for e in previous {
            if roots.iter().any(|r| e.path.starts_with(&path_key(r))) && !seen.contains(&e.path) {
                self.conn
                    .execute("DELETE FROM entries WHERE path = ?1", params![e.path])
                    .map_err(|e| format!("library: {e}"))?;
                stats.removed += 1;
            }
        }
        Ok(stats)
    }

    pub fn entries(&self) -> Result<Vec<Entry>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, kind, uid, name, client, categories, tags, description, width, height, depth, materials, modified, hash, thumbnail, favorite, collection FROM entries ORDER BY name")
            .map_err(|e| format!("library: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Entry {
                    path: r.get(0)?,
                    kind: r.get(1)?,
                    uid: r.get(2)?,
                    name: r.get(3)?,
                    client: r.get(4)?,
                    categories: unlist(&r.get::<_, String>(5)?),
                    tags: unlist(&r.get::<_, String>(6)?),
                    description: r.get(7)?,
                    width: r.get(8)?,
                    height: r.get(9)?,
                    depth: r.get(10)?,
                    materials: unlist(&r.get::<_, String>(11)?),
                    modified: r.get::<_, i64>(12)? as u64,
                    hash: r.get(13)?,
                    thumbnail: r.get(14)?,
                    favorite: r.get::<_, i64>(15)? != 0,
                    collection: r.get(16)?,
                })
            })
            .map_err(|e| format!("library: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("library: {e}"))
    }

    /// Filtered search: free text over name/categories/tags/materials, plus exact facets.
    pub fn search(&self, q: &Search) -> Result<Vec<Entry>, String> {
        let text = q.text.to_lowercase();
        let mut out: Vec<Entry> = self
            .entries()?
            .into_iter()
            .filter(|e| e.kind == q.kind.as_deref().unwrap_or(&e.kind))
            .filter(|e| {
                if text.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {} {} {} {}",
                    e.name,
                    e.description,
                    e.categories.join(" "),
                    e.tags.join(" "),
                    e.materials.join(" ")
                )
                .to_lowercase();
                text.split_whitespace().all(|w| hay.contains(w))
            })
            .filter(|e| {
                q.category
                    .as_ref()
                    .is_none_or(|c| e.categories.iter().any(|x| x.eq_ignore_ascii_case(c)))
            })
            .filter(|e| {
                q.tag
                    .as_ref()
                    .is_none_or(|t| e.tags.iter().any(|x| x.eq_ignore_ascii_case(t)))
            })
            .filter(|e| {
                q.material
                    .as_ref()
                    .is_none_or(|m| e.materials.iter().any(|x| x.eq_ignore_ascii_case(m)))
            })
            .collect();
        out.truncate(q.limit.max(1));
        Ok(out)
    }

    /// Writes categories, tags and description into a part file and refreshes its row.
    pub fn set_metadata(
        &mut self,
        path: &Path,
        categories: &[String],
        tags: &[String],
        description: &str,
    ) -> Result<Entry, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut p = Project::load(&text)?;
        p.categories = categories.to_vec();
        p.tags = tags.to_vec();
        p.description = description.into();
        p.ensure_uid();
        crate::write(path, p.save()).map_err(|e| format!("{}: {e}", path.display()))?;
        let e = Entry::from_part(path, &p);
        self.upsert(&e)?;
        Ok(e)
    }

    /// Marks one row as favorite. The file is untouched.
    pub fn set_favorite(&self, path: &Path, favorite: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE entries SET favorite = ?1 WHERE path = ?2",
                params![favorite, path_key(path)],
            )
            .map_err(|e| format!("library: {e}"))?;
        Ok(())
    }

    /// Sets the collection label of one row. The file is untouched.
    pub fn set_collection(&self, path: &Path, collection: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE entries SET collection = ?1 WHERE path = ?2",
                params![collection, path_key(path)],
            )
            .map_err(|e| format!("library: {e}"))?;
        Ok(())
    }

    /// Sets the cached thumbnail reference of one row. The file is untouched.
    pub fn set_thumbnail(&self, path: &Path, thumbnail: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE entries SET thumbnail = ?1 WHERE path = ?2",
                params![thumbnail, path_key(path)],
            )
            .map_err(|e| format!("library: {e}"))?;
        Ok(())
    }

    /// Removes one row (the file stays).
    pub fn forget(&self, path: &Path) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM entries WHERE path = ?1",
                params![path_key(path)],
            )
            .map_err(|e| format!("library: {e}"))?;
        Ok(())
    }
}

/// Search facets.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Search {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_limit() -> usize {
    200
}

fn list(v: &[String]) -> String {
    v.join("\u{1f}")
}

fn unlist(s: &str) -> Vec<String> {
    if s.is_empty() {
        Vec::new()
    } else {
        s.split('\u{1f}').map(str::to_string).collect()
    }
}

/// Library roots kept in the config directory.
pub fn roots_path() -> Option<PathBuf> {
    design::catalog::config_dir().map(|d| d.join("library-roots.json"))
}

pub fn roots() -> Vec<PathBuf> {
    roots_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .map(|v| v.into_iter().map(PathBuf::from).collect())
        .unwrap_or_default()
}

pub fn set_roots(list: &[PathBuf]) -> Result<(), String> {
    let path = roots_path().ok_or("no config directory for the part library")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let data = serde_json::to_string_pretty(
        &list
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
    )
    .map_err(|e| e.to_string())?;
    crate::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether `path` is inside one of the library roots (a file is not inside its own parent's sibling
/// with a shared prefix, which a plain string prefix would accept).
pub fn under_root(path: &Path, roots: &[PathBuf]) -> bool {
    let file = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    roots.iter().any(|root| {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        file.starts_with(root)
    })
}

/// Recursively collects candidate files, skipping hidden folders and build output.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        if path.is_dir() {
            walk(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-lib-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn columns(index: &Index) -> Vec<String> {
        let mut stmt = index.conn.prepare("PRAGMA table_info(entries)").unwrap();
        let rows = stmt.query_map([], |r| r.get::<_, String>(1)).unwrap();
        rows.collect::<Result<Vec<_>, _>>().unwrap()
    }

    fn sample_entry(path: &Path) -> Entry {
        Entry {
            path: path_key(path),
            kind: "part".into(),
            uid: "u1".into(),
            name: "Base 600".into(),
            client: String::new(),
            categories: vec!["Kitchen base".into()],
            tags: vec!["60 cm".into()],
            description: "drawer base".into(),
            width: Some(600.0),
            height: Some(720.0),
            depth: Some(560.0),
            materials: vec!["Board".into()],
            modified: 7,
            hash: "abc".into(),
            thumbnail: String::new(),
            favorite: false,
            collection: String::new(),
        }
    }

    #[test]
    fn indexes_and_searches_parts() {
        let dir = scratch("index");
        let mut s = design::Session::new(Project::new("Base 600"));
        s.execute(
            "material.add",
            &json!({"name": "Board", "thickness": 18.0, "price": 20.0}),
        )
        .unwrap();
        s.execute("cabinet.add", &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board", "doors": 1})).unwrap();
        s.project.categories = vec!["Kitchen base".into()];
        s.project.tags = vec!["60 cm".into()];
        let file = dir.join("base.cabprt");
        crate::write(&file, s.project.save()).unwrap();
        let db = dir.join("index.sqlite");
        let mut index = Index::open_at(&db).unwrap();
        let stats = index.reindex(std::slice::from_ref(&dir)).unwrap();
        assert_eq!(stats.parts, 1);
        let found = index
            .search(&Search {
                text: "kitchen".into(),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Base 600");
        assert_eq!(found[0].width, Some(600.0));
        let none = index
            .search(&Search {
                category: Some("Closet".into()),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert!(none.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reindex_forgets_deleted_files() {
        let dir = scratch("forget");
        let mut s = design::Session::new(Project::new("Shelf"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 400.0, "height": 720.0, "depth": 300.0, "material": "Board"}),
        )
        .unwrap();
        let file = dir.join("shelf.cabprt");
        crate::write(&file, s.project.save()).unwrap();
        let mut index = Index::open_at(&dir.join("index.sqlite")).unwrap();
        assert_eq!(index.reindex(std::slice::from_ref(&dir)).unwrap().parts, 1);
        std::fs::remove_file(&file).unwrap();
        let stats = index.reindex(std::slice::from_ref(&dir)).unwrap();
        assert_eq!(stats.parts, 0);
        assert_eq!(stats.removed, 1);
        assert!(index.entries().unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fresh_database_has_annotation_columns() {
        let dir = scratch("fresh-columns");
        let index = Index::open_at(&dir.join("index.sqlite")).unwrap();
        let cols = columns(&index);
        assert!(cols.iter().any(|c| c == "thumbnail"));
        assert!(cols.iter().any(|c| c == "favorite"));
        assert!(cols.iter().any(|c| c == "collection"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_database_migrates_annotation_columns() {
        let dir = scratch("old-columns");
        let db = dir.join("index.sqlite");
        let old = rusqlite::Connection::open(&db).unwrap();
        old.execute_batch(
            "CREATE TABLE entries (
                path TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                uid TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL,
                client TEXT NOT NULL DEFAULT '',
                categories TEXT NOT NULL DEFAULT '',
                tags TEXT NOT NULL DEFAULT '',
                description TEXT NOT NULL DEFAULT '',
                width REAL,
                height REAL,
                depth REAL,
                materials TEXT NOT NULL DEFAULT '',
                modified INTEGER NOT NULL DEFAULT 0,
                hash TEXT NOT NULL DEFAULT ''
            );
            INSERT INTO entries (path, kind, name) VALUES ('/legacy/old.cabprt', 'part', 'Legacy');",
        )
        .unwrap();
        drop(old);

        let index = Index::open_at(&db).unwrap();
        let cols = columns(&index);
        assert!(cols.iter().any(|c| c == "thumbnail"));
        assert!(cols.iter().any(|c| c == "favorite"));
        assert!(cols.iter().any(|c| c == "collection"));
        let rows = index.entries().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Legacy");
        assert!(rows[0].thumbnail.is_empty());
        assert!(!rows[0].favorite);
        assert!(rows[0].collection.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn upsert_roundtrips_annotations() {
        let dir = scratch("roundtrip");
        let file = dir.join("base.cabprt");
        let index = Index::open_at(&dir.join("index.sqlite")).unwrap();
        let mut e = sample_entry(&file);
        e.thumbnail = "thumbs/base.png".into();
        e.favorite = true;
        e.collection = "Tall units".into();
        index.upsert(&e).unwrap();

        let rows = index.entries().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0], e);

        drop(index);
        let reopened = Index::open_at(&dir.join("index.sqlite")).unwrap();
        assert_eq!(reopened.entries().unwrap(), vec![e]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn annotation_updates_persist_after_reopen() {
        let dir = scratch("annotations");
        let file = dir.join("base.cabprt");
        let db = dir.join("index.sqlite");
        let index = Index::open_at(&db).unwrap();
        index.upsert(&sample_entry(&file)).unwrap();
        index.set_favorite(&file, true).unwrap();
        index.set_collection(&file, "Tall units").unwrap();
        index.set_thumbnail(&file, "thumbs/base.png").unwrap();
        drop(index);

        let reopened = Index::open_at(&db).unwrap();
        let rows = reopened.entries().unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].favorite);
        assert_eq!(rows[0].collection, "Tall units");
        assert_eq!(rows[0].thumbnail, "thumbs/base.png");

        reopened.set_favorite(&file, false).unwrap();
        drop(reopened);
        let reopened = Index::open_at(&db).unwrap();
        assert!(!reopened.entries().unwrap()[0].favorite);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reindex_keeps_annotations() {
        let dir = scratch("reindex-annotations");
        let mut s = design::Session::new(Project::new("Tall"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 400.0, "height": 2200.0, "depth": 600.0, "material": "Board"}),
        )
        .unwrap();
        let file = dir.join("tall.cabprt");
        crate::write(&file, s.project.save()).unwrap();
        let mut index = Index::open_at(&dir.join("index.sqlite")).unwrap();
        index.reindex(std::slice::from_ref(&dir)).unwrap();
        index.set_favorite(&file, true).unwrap();
        index.set_collection(&file, "Tall units").unwrap();
        index.set_thumbnail(&file, "thumbs/tall.png").unwrap();

        index.reindex(std::slice::from_ref(&dir)).unwrap();
        let rows = index.entries().unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].favorite);
        assert_eq!(rows[0].collection, "Tall units");
        assert_eq!(rows[0].thumbnail, "thumbs/tall.png");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn indexes_one_file_and_keeps_annotations() {
        let dir = scratch("index-one");
        let mut s = design::Session::new(Project::new("Base 600"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        s.execute("cabinet.add", &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board", "doors": 1})).unwrap();
        let file = dir.join("base.cabprt");
        crate::write(&file, s.project.save()).unwrap();
        let index = Index::open_at(&dir.join("index.sqlite")).unwrap();
        let entry = index.index_file(&file).unwrap().unwrap();
        assert_eq!(entry.kind, "part");
        assert_eq!(entry.name, "Base 600");
        index.set_thumbnail(&file, "thumbs/base.png").unwrap();
        index.set_collection(&file, "Kitchen").unwrap();
        let again = index.index_file(&file).unwrap().unwrap();
        assert_eq!(again.thumbnail, "thumbs/base.png");
        assert_eq!(again.collection, "Kitchen");
        assert_eq!(index.entries().unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn under_root_checks_path_boundaries() {
        let dir = scratch("roots");
        let root = dir.join("lib");
        let sub = root.join("kitchen");
        let sibling = dir.join("library");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        let file = sub.join("base.cabprt");
        let other = sibling.join("other.cabprt");
        std::fs::write(&file, "{}").unwrap();
        std::fs::write(&other, "{}").unwrap();
        assert!(under_root(&file, std::slice::from_ref(&root)));
        assert!(!under_root(&other, &[root]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn entry_json_accepts_the_old_shape() {
        let e: Entry = serde_json::from_value(
            json!({"path": "/p/base.cabprt", "kind": "part", "name": "Base"}),
        )
        .unwrap();
        assert_eq!(e.name, "Base");
        assert!(!e.favorite);
        assert!(e.collection.is_empty());
        assert!(e.thumbnail.is_empty());
    }
}
