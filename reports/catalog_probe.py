#!/usr/bin/env python3
"""Hanni SQLite data-model probe (research only, Python stdlib, no network).

Run:  python3 -I reports/catalog_probe.py   (uses a temp dir, deletes it afterwards)
EXPERIMENTAL SCHEMA: this is a research probe, not the proposed M1 schema and not production code.
It uses Python's sqlite3/unicodedata as stand-ins, so Rust bindings, the bundled SQLite build and
the Unicode logic in apps/desktop/src/layout.rs are NOT tested. Linux only; no power-loss test.
Exit code 0 only if every check passes. "NOTE" lines are observed limits.
Schema mirrors apps/desktop/src/layout.rs: full UUIDs in the catalog, short ID only in
the folder name, relative filenames, canonical-caseless comparison keys.
"""
import hashlib, json, os, shutil, sqlite3, subprocess, sys, tempfile, unicodedata, uuid
from pathlib import Path

SCHEMA_V1 = """
CREATE TABLE book (
  id          TEXT PRIMARY KEY CHECK (length(id)=36 AND id=lower(id)),   -- full UUID, identity
  title       TEXT NOT NULL,
  folder_rel  TEXT NOT NULL,            -- relative to library root, e.g. 'Foundation - Isaac Asimov [a81f24bc901e]'
  folder_key  TEXT NOT NULL UNIQUE,     -- normalized comparison key (NFD+casefold+NFD)
  created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
) STRICT;
CREATE TABLE contributor (              -- a person/entity; name is NOT unique
  id       TEXT PRIMARY KEY CHECK (length(id)=36),
  name     TEXT NOT NULL,
  name_key TEXT NOT NULL                -- non-unique index: lookup aid only, never identity
) STRICT;
CREATE INDEX contributor_name_key ON contributor(name_key);
CREATE TABLE book_contributor (
  book_id        TEXT NOT NULL REFERENCES book(id) ON DELETE CASCADE,
  contributor_id TEXT NOT NULL REFERENCES contributor(id),
  role           TEXT NOT NULL DEFAULT 'author',
  position       INTEGER NOT NULL,
  PRIMARY KEY (book_id, contributor_id, role)
) STRICT;
CREATE TABLE asset (                    -- a stored file; many per book, many per format
  id        TEXT PRIMARY KEY CHECK (length(id)=36),
  book_id   TEXT NOT NULL REFERENCES book(id) ON DELETE CASCADE,
  format    TEXT NOT NULL,
  label     TEXT,                       -- known edition label, may be NULL
  filename  TEXT NOT NULL,              -- relative to book.folder_rel, as on disk
  name_key  TEXT NOT NULL,
  sha256    TEXT NOT NULL CHECK (length(sha256)=64),
  size      INTEGER NOT NULL,
  UNIQUE (book_id, name_key)            -- case/normalization-insensitive collision guard
) STRICT;
CREATE INDEX asset_sha256 ON asset(sha256);   -- NOT unique: hash is evidence, not identity
CREATE TABLE import_job (               -- written BEFORE any file is staged/published
  id          TEXT PRIMARY KEY,
  book_id     TEXT NOT NULL,            -- planned, not yet in book
  asset_id    TEXT NOT NULL,
  folder_rel  TEXT NOT NULL,
  filename    TEXT NOT NULL,
  sha256      TEXT NOT NULL,
  state       TEXT NOT NULL CHECK (state IN ('planned','published')),
  UNIQUE (folder_rel)
) STRICT;
CREATE VIRTUAL TABLE search_cjk USING fts5(title, people, book_id UNINDEXED, tokenize='trigram');
CREATE VIRTUAL TABLE search USING fts5(title, people, book_id UNINDEXED, tokenize='unicode61 remove_diacritics 2');
"""

# PROPOSED M1 catalog (see reports/Hanni library data model.md). Unlike SCHEMA_V1 above (experimental), this is the
# recommended shape; the probe only smoke-tests that it loads and that its constraints reject what they should.
SCHEMA_M1_PROPOSED = """
CREATE TABLE catalog_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;   -- e.g. key_algorithm
CREATE TABLE book (
  id          TEXT PRIMARY KEY CHECK (length(id)=36 AND id=lower(id)),
  title       TEXT NOT NULL CHECK (title<>''),
  sort_title  TEXT NOT NULL,
  folder      TEXT NOT NULL CHECK (folder<>'' AND instr(folder,'/')=0 AND instr(folder,char(92))=0),
  folder_key  TEXT NOT NULL UNIQUE,
  sidecar_stale INTEGER NOT NULL DEFAULT 0 CHECK (sidecar_stale IN (0,1)),
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL
) STRICT;
CREATE TABLE contributor (
  id TEXT PRIMARY KEY CHECK (length(id)=36 AND id=lower(id)),
  display_name TEXT NOT NULL CHECK (display_name<>''),
  sort_name TEXT
) STRICT;
CREATE TABLE contribution (
  book_id      TEXT NOT NULL REFERENCES book(id) ON DELETE CASCADE,
  contributor_id TEXT NOT NULL REFERENCES contributor(id) ON DELETE RESTRICT,
  position     INTEGER NOT NULL CHECK (position>=0),
  role         TEXT NOT NULL DEFAULT 'author' CHECK (role IN ('author','editor','translator','illustrator','other')),
  PRIMARY KEY (book_id, position),
  UNIQUE (book_id, contributor_id, role)
) STRICT;
CREATE INDEX contribution_by_person ON contribution(contributor_id);
CREATE TABLE asset (
  id        TEXT PRIMARY KEY CHECK (length(id)=36 AND id=lower(id)),
  book_id   TEXT NOT NULL REFERENCES book(id) ON DELETE CASCADE,
  filename  TEXT NOT NULL CHECK (filename<>'' AND instr(filename,'/')=0 AND instr(filename,char(92))=0),
  filename_key TEXT NOT NULL,
  format    TEXT NOT NULL CHECK (format IN ('epub','pdf')),
  label     TEXT,
  size_bytes INTEGER NOT NULL CHECK (size_bytes>=0),
  sha256    TEXT NOT NULL CHECK (length(sha256)=64 AND sha256=lower(sha256) AND sha256 NOT GLOB '*[^0-9a-f]*'),
  added_at  TEXT NOT NULL,
  UNIQUE (book_id, filename_key)
) STRICT;
CREATE INDEX asset_sha256 ON asset(sha256);
CREATE TABLE import_job (
  id TEXT PRIMARY KEY, book_id TEXT NOT NULL, asset_id TEXT NOT NULL,
  folder TEXT NOT NULL UNIQUE, folder_key TEXT NOT NULL UNIQUE,
  filename TEXT NOT NULL, size_bytes INTEGER NOT NULL, sha256 TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('planned','published')), created_at TEXT NOT NULL
) STRICT;
"""

def key(s):  # same idea as caseless::canonical_caseless_match in layout.rs
    nfd = lambda x: unicodedata.normalize("NFD", x)
    return nfd(nfd(s).casefold())

def connect(path):
    c = sqlite3.connect(path, isolation_level=None)   # explicit BEGIN/COMMIT
    c.execute("PRAGMA foreign_keys=ON")               # off by default, per-connection
    c.execute("PRAGMA busy_timeout=2000")
    return c

def init(c, wal=True):
    if wal: c.execute("PRAGMA journal_mode=WAL")
    c.executescript("BEGIN;\n" + SCHEMA_V1 + "\nPRAGMA user_version=1;\nCOMMIT;")

def add_book(c, title, people, files, folder_hint=None):
    """files: [(format,label,filename,bytes)]. One transaction = book + contributors + assets + FTS."""
    bid = str(uuid.uuid4()); folder = f"{title} - {', '.join(people)} [{bid.replace('-','')[:12]}]"
    c.execute("BEGIN IMMEDIATE")
    try:
        c.execute("INSERT INTO book(id,title,folder_rel,folder_key) VALUES(?,?,?,?)", (bid,title,folder,key(folder)))
        for i,p in enumerate(people):
            pid = p if isinstance(p, str) and len(p)==36 else None
            if pid is None:
                pid = str(uuid.uuid4()); c.execute("INSERT INTO contributor VALUES(?,?,?)", (pid,p,key(p)))
            c.execute("INSERT INTO book_contributor VALUES(?,?,?,?)", (bid,pid,'author',i))
        for fmt,label,fn,data in files:
            c.execute("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?)",
                (str(uuid.uuid4()),bid,fmt,label,fn,key(fn),hashlib.sha256(data).hexdigest(),len(data)))
        names = ' '.join(p for p in people if len(p)!=36)
        for t in ("search","search_cjk"):
            c.execute(f"INSERT INTO {t}(title,people,book_id) VALUES(?,?,?)", (title,names,bid))
        c.execute("COMMIT")
    except Exception:
        c.execute("ROLLBACK"); raise
    return bid, folder

results = []
def check(name, cond, note=""):
    results.append(bool(cond)); print(("PASS " if cond else "FAIL ")+name+(f"  [{note}]" if note else ""))
def note(msg): print("NOTE "+msg)

def t_identity(c):
    a,_ = add_book(c,"Foundation",["Isaac Asimov"],[("epub",None,"Foundation.epub",b"A"),("epub",None,"Foundation (2).epub",b"B"),("pdf",None,"Foundation.pdf",b"C")])
    b,_ = add_book(c,"Foundation",["Isaac Asimov"],[("epub",None,"Foundation.epub",b"D")])
    check("same title+author => two distinct books (title is not identity)", a!=b)
    n = c.execute("SELECT count(*) FROM contributor WHERE name='Isaac Asimov'").fetchone()[0]
    check("same contributor name => separate rows unless caller reuses an ID", n==2,
          "name merge is an explicit user/app decision, never automatic")
    pid = c.execute("SELECT id FROM contributor LIMIT 1").fetchone()[0]
    c2,_ = add_book(c,"Second Foundation",[pid],[("epub",None,"Second Foundation.epub",b"E")])
    check("reusing contributor ID links two books to one person",
          c.execute("SELECT count(DISTINCT book_id) FROM book_contributor WHERE contributor_id=?",(pid,)).fetchone()[0]==2)
    check("two EPUBs in one book (different files)", c.execute("SELECT count(*) FROM asset WHERE book_id=? AND format='epub'",(a,)).fetchone()[0]==2)
    check("full 36-char UUIDs stored; short id only in folder_rel",
          all(len(r[0])==36 and r[0].replace('-','')[:12] in r[1] for r in c.execute("SELECT id,folder_rel FROM book")))
    try: c.execute("INSERT INTO book VALUES('ABC','x','y','z','t')"); ok=False
    except sqlite3.IntegrityError: ok=True
    check("CHECK rejects malformed/non-lowercase UUID", ok)

def t_paths(c):
    bid = c.execute("SELECT book_id FROM asset WHERE filename='Foundation (2).epub'").fetchone()[0]
    def ins(fn):
        try: c.execute("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?)",(str(uuid.uuid4()),bid,'epub',None,fn,key(fn),"0"*64,1)); return True
        except sqlite3.IntegrityError: return False
    nfc, nfd = "Caf\u00e9.epub", "Cafe\u0301.epub"   # explicit escapes: editors may silently renormalize literals
    check("NFC and NFD spellings of 'Caf\u00e9.epub' differ in bytes but collide via key", nfc!=nfd and ins(nfc) and not ins(nfd))
    check("case variant collides via key (non-ASCII too: 'Ä' vs 'ä')", ins("Ärger.epub") and not ins("ärger.epub"))
    check("German ß vs 'SS' collide (casefold), as layout.rs", ins("Straße.epub") and not ins("STRASSE.epub"))
    # NOCASE only folds ASCII - why a stored key is needed
    r = c.execute("SELECT 'Ä' = 'ä' COLLATE NOCASE").fetchone()[0]
    check("built-in NOCASE does NOT fold non-ASCII (so keys are app-computed)", r==0)
    note("key() uses Python unicodedata; the Rust app must use the SAME algorithm/Unicode version for stored keys; store a key_version or rebuild keys on upgrade")

def t_hash_dups(c):
    c.execute("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?)",(str(uuid.uuid4()),c.execute("SELECT id FROM book LIMIT 1").fetchone()[0],'epub','dup','dup.epub',key('dup.epub'),hashlib.sha256(b"A").hexdigest(),1))
    rows = c.execute("SELECT count(*) FROM asset WHERE sha256=?",(hashlib.sha256(b"A").hexdigest(),)).fetchone()[0]
    check("schema allows same hash in several assets (hash is not a key)", rows>=2)
    before = (c.total_changes, c.execute("SELECT (SELECT count(*) FROM book),(SELECT count(*) FROM asset)").fetchone())
    hit = c.execute("SELECT a.id,b.title FROM asset a JOIN book b ON b.id=a.book_id WHERE a.sha256=? LIMIT 1",(hashlib.sha256(b"A").hexdigest(),)).fetchone()
    # policy: user chose 'skip identical' => the code path performs no writes at all
    after = (c.total_changes, c.execute("SELECT (SELECT count(*) FROM book),(SELECT count(*) FROM asset)").fetchone())
    check("duplicate detected by indexed lookup; skip = zero writes (total_changes and row counts unchanged)", hit and before==after,
          "only the lookup is exercised; the importer's skip prompt is not modelled")
    note("hash lookup finds identical bytes only; same-title different-bytes stays a separate book (tested above)")

def t_fts(c):
    add_book(c,"Café au lait",["José Álvarez"],[("epub",None,"cafe.epub",b"1")])
    add_book(c,"東京の夜",["村上 春樹"],[("epub",None,"tokyo.epub",b"2")])
    add_book(c,"Мастер и Маргарита",["Михаил Булгаков"],[("epub",None,"m.epub",b"3")])
    q = lambda t,s: len(c.execute(f"SELECT book_id FROM {t} WHERE {t} MATCH ?",(s,)).fetchall())
    check("unicode61+remove_diacritics=2: 'cafe' finds 'Café', 'alvarez' finds 'Álvarez'", q("search","cafe")==1 and q("search","alvarez")==1)
    check("unicode61 is case-insensitive for Cyrillic ('маргарита')", q("search","маргарита")==1)
    check("unicode61 prefix query 'caf*'", q("search","caf*")==1)
    j_sub = q("search","京"); j_tri = q("search_cjk",'"東京の"')
    check("unicode61 can NOT find a single CJK char inside an unsegmented run", j_sub==0, f"hits={j_sub}")
    check("trigram finds >=3-char CJK substring", j_tri==1)
    check("trigram: 2-char CJK query '東京' returns nothing via MATCH", q("search_cjk",'"東京"')==0)
    like = len(c.execute("SELECT 1 FROM search_cjk WHERE title LIKE '%東京%'").fetchall())
    note(f"2-char CJK via LIKE on the FTS table works={like==1}; plain LIKE fallback (scan) is fine for a personal library")
    tri_cafe = q("search_cjk","cafe")
    check("trigram: ASCII case-insensitive ('CAF' matches 'Café' prefix trigram 'caf')", q("search_cjk","CAF")==1)
    check("trigram: accents NOT folded ('cafe' misses 'Café')", tri_cafe==0)
    note(f"trigram 'cafe' vs title 'Café au lait': hits={tri_cafe} (no diacritic folding in trigram by default)")
    note("FTS5 tables here are standalone and written in the same transaction as book rows; contributor edits must rewrite the FTS row; 'INSERT INTO search(search) VALUES(''rebuild'')' only applies to external-content tables, so keep a rebuild-from-catalog routine")

def t_recovery(root):
    """File-system/catalog recovery matrix for an interrupted import, incl. metadata.json."""
    lib = root/"lib"; (lib/"books").mkdir(parents=True); (lib/".staging").mkdir()
    db = lib/"catalog.db"; c = connect(db); init(c)
    data = b"epub-bytes"; sha = hashlib.sha256(data).hexdigest()
    def plan(title):
        bid, aid = str(uuid.uuid4()), str(uuid.uuid4()); folder = f"books/{title} [{bid.replace('-','')[:12]}]"
        c.execute("INSERT INTO import_job VALUES(?,?,?,?,?,?, 'planned')",(str(uuid.uuid4()),bid,aid,folder,f"{title}.epub",sha))
        return bid,aid,folder
    def meta(bid,aid,fn,title): return {"schema_version":1,"book_id":bid,"title":title,"files":[{"asset_id":aid,"filename":fn,"format":"epub","sha256":sha}]}
    def publish(bid,aid,folder,fn,title):
        stage = lib/".staging"/aid; stage.mkdir(); (stage/fn).write_bytes(data)
        (stage/"metadata.json").write_text(json.dumps(meta(bid,aid,fn,title)))
        os.rename(stage, lib/folder)        # atomic same-filesystem rename; fails if dir exists non-empty
        c.execute("UPDATE import_job SET state='published' WHERE book_id=?",(bid,))
    def commit(bid,aid,folder,fn,title):
        c.execute("BEGIN IMMEDIATE")
        c.execute("INSERT INTO book(id,title,folder_rel,folder_key) VALUES(?,?,?,?)",(bid,title,folder,key(folder)))
        c.execute("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?)",(aid,bid,'epub',None,fn,key(fn),sha,len(data)))
        c.execute("DELETE FROM import_job WHERE book_id=?",(bid,)); c.execute("COMMIT")
    def reconcile():
        """Return list of (case, action). Never deletes or overwrites unknown content."""
        out=[]
        for j in c.execute("SELECT book_id,asset_id,folder_rel,filename,sha256,state FROM import_job").fetchall():
            bid,aid,folder,fn,jsha,state = j; d = lib/folder
            if not d.exists(): out.append((folder,"discard job: nothing published")); c.execute("DELETE FROM import_job WHERE book_id=?",(bid,)); continue
            mj = d/"metadata.json"; f = d/fn
            if not (mj.exists() and f.exists()): out.append((folder,"AMBIGUOUS: report, touch nothing")); continue
            m = json.loads(mj.read_text())
            if m["book_id"]==bid and hashlib.sha256(f.read_bytes()).hexdigest()==jsha:
                commit(bid,aid,folder,fn,m["title"]); out.append((folder,"owned+verified: committed"))
            else: out.append((folder,"AMBIGUOUS: id/hash mismatch, report"))
        known = {r[0] for r in c.execute("SELECT folder_rel FROM book")}
        for d in (lib/"books").iterdir():
            if f"books/{d.name}" not in known and not any(f"books/{d.name}"==r[0] for r in c.execute("SELECT folder_rel FROM import_job")):
                out.append((d.name,"ORPHAN folder (no job, no book): report, never auto-delete"))
        return out
    # A: crash after planning, before publish
    a = plan("A Planned"); (lib/".staging"/a[1]).mkdir(); (lib/".staging"/a[1]/"partial.epub").write_bytes(data[:3])
    # B: crash after publish, before catalog commit
    b = plan("B Published"); publish(*b,"B Published.epub","B Published")
    # C: committed fully, then metadata.json lost
    cc = plan("C Committed"); publish(*cc,"C Committed.epub","C Committed"); commit(*cc,"C Committed.epub","C Committed"); (lib/cc[2]/"metadata.json").unlink()
    # D: unknown folder dropped in by user
    (lib/"books"/"Stranger [deadbeef0000]").mkdir(); (lib/"books"/"Stranger [deadbeef0000]"/"x.epub").write_bytes(b"?")
    # E: published but metadata.json corrupted/foreign
    e = plan("E Foreign"); publish(*e,"E Foreign.epub","E Foreign"); (lib/e[2]/"metadata.json").write_text(json.dumps(meta(str(uuid.uuid4()),e[1],"E Foreign.epub","E Foreign")))
    res = dict(reconcile())
    check("A: planned-only job w/o published folder discarded", res.get(a[2])=="discard job: nothing published")
    check("B: published+owned+hash-verified => committed on restart", res.get(b[2])=="owned+verified: committed"
          and c.execute("SELECT count(*) FROM book WHERE id=?",(b[0],)).fetchone()[0]==1)
    check("D: unknown folder reported as ORPHAN, left intact", res.get("Stranger [deadbeef0000]","").startswith("ORPHAN") and (lib/"books"/"Stranger [deadbeef0000]"/"x.epub").exists())
    check("E: metadata.json with other book_id => AMBIGUOUS, not adopted", res.get(e[2],"").startswith("AMBIGUOUS")
          and c.execute("SELECT count(*) FROM book WHERE id=?",(e[0],)).fetchone()[0]==0)
    check("A: leftover .staging dir is detectable (not under books/)", (lib/".staging"/a[1]).exists())
    # C: regenerate metadata.json from catalog
    row = c.execute("SELECT b.id,b.title,b.folder_rel FROM book b WHERE b.id=?",(cc[0],)).fetchone()
    files = [{"asset_id":r[0],"filename":r[1],"format":r[2],"sha256":r[3]} for r in c.execute("SELECT id,filename,format,sha256 FROM asset WHERE book_id=? ORDER BY filename",(cc[0],))]
    (lib/row[2]/"metadata.json").write_text(json.dumps({"schema_version":1,"book_id":row[0],"title":row[1],"files":files}))
    check("C: metadata.json is fully regenerable from catalog rows", json.loads((lib/row[2]/"metadata.json").read_text())["files"][0]["asset_id"]==cc[1])
    # rebuild catalog from metadata.json alone (catalog loss)
    c.close(); os.remove(db)
    for p in (db.with_suffix(".db-wal"), db.with_suffix(".db-shm")):
        if p.exists(): p.unlink()
    c = connect(db); init(c); n=0
    for mjp in (lib/"books").glob("*/metadata.json"):
        m = json.loads(mjp.read_text()); folder = f"books/{mjp.parent.name}"
        c.execute("INSERT INTO book(id,title,folder_rel,folder_key) VALUES(?,?,?,?)",(m["book_id"],m["title"],folder,key(folder)))
        for f in m["files"]:
            c.execute("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?)",(f["asset_id"],m["book_id"],f["format"],None,f["filename"],key(f["filename"]),f["sha256"],0)); n+=1
    check("catalog rebuilt from metadata.json files alone (same IDs)", n>=2 and c.execute("SELECT count(*) FROM book WHERE id=?",(cc[0],)).fetchone()[0]==1)
    note("rebuild loses what metadata.json does not carry: contributor identity/merges, user edits unless mirrored, sizes, FTS (must be reindexed)")
    # moved library
    moved = root/"moved"; c.close(); shutil.move(str(lib), str(moved))
    c = connect(moved/"catalog.db")
    rel = c.execute("SELECT folder_rel,(SELECT filename FROM asset WHERE book_id=book.id) FROM book LIMIT 1").fetchone()
    check("library moved to new root: relative paths still resolve", (moved/rel[0]/rel[1]).exists())
    c.close()

def t_proposed():
    c = connect(":memory:"); c.executescript(SCHEMA_M1_PROPOSED)
    U = lambda: str(uuid.uuid4()); now = "2026-01-01T00:00:00Z"; sha = hashlib.sha256(b"x").hexdigest()
    def bad(sql, args=()):
        try: c.execute(sql, args); return False
        except sqlite3.IntegrityError: return True
    def book(title, folder):
        b = U(); c.execute("INSERT INTO book(id,title,sort_title,folder,folder_key,created_at,updated_at) VALUES(?,?,?,?,?,?,?)",
                           (b,title,title.lower(),folder,key(folder),now,now)); return b
    a = book("Foundation","Foundation [aaaaaaaaaaaa]"); b = book("Foundation","Foundation [bbbbbbbbbbbb]")
    check("proposed: same title in two books is allowed (title is not identity)", a!=b)
    check("proposed: duplicate folder_key rejected", bad("INSERT INTO book(id,title,sort_title,folder,folder_key,created_at,updated_at) VALUES(?,?,?,?,?,?,?)",
          (U(),"x","x","FOUNDATION [AAAAAAAAAAAA]",key("FOUNDATION [AAAAAAAAAAAA]"),now,now)))
    check("proposed: folder containing a path separator rejected", bad("INSERT INTO book(id,title,sort_title,folder,folder_key,created_at,updated_at) VALUES(?,?,?,?,?,?,?)",
          (U(),"x","x","a/b","a/b",now,now)))
    author, artist, namesake = U(), U(), U()
    c.executemany("INSERT INTO contributor(id, display_name) VALUES (?, ?)",
                  [(author, "Isaac Asimov"), (artist, "Alex Lee"), (namesake, "Alex Lee")])
    credit = "INSERT INTO contribution(book_id, contributor_id, role, position) VALUES (?, ?, ?, ?)"
    c.executemany(credit, [(a, author, "author", 0), (b, author, "author", 0),
                           (a, artist, "illustrator", 1), (a, artist, "editor", 2)])
    credits = "SELECT contributor_id, role FROM contribution WHERE book_id=? ORDER BY position"
    check("shared author and edition-specific credits in order",
          c.execute(credits, (a,)).fetchall() == [(author, "author"), (artist, "illustrator"), (artist, "editor")]
          and c.execute(credits, (b,)).fetchall() == [(author, "author")])
    check("namesakes have separate identities",
          c.execute("SELECT count(*) FROM contributor WHERE display_name='Alex Lee'").fetchone()[0] == 2)
    check("duplicate position rejected", bad(credit, (a, namesake, "translator", 1)))
    check("duplicate role for the same contributor and book rejected", bad(credit, (a, artist, "editor", 3)))
    check("unknown role rejected", bad(credit, (a, namesake, "wizard", 3)))
    check("credits require both a book and a contributor",
          bad(credit, (U(), author, "author", 0)) and bad(credit, (a, U(), "author", 3)))
    check("cannot delete a credited contributor", bad("DELETE FROM contributor WHERE id=?", (author,)))
    ins = lambda bk,fn,fmt,h=sha: ("INSERT INTO asset(id,book_id,filename,filename_key,format,size_bytes,sha256,added_at) VALUES(?,?,?,?,?,1,?,?)",(U(),bk,fn,key(fn),fmt,h,now))
    c.execute(*ins(a,"Foundation.epub","epub")); c.execute(*ins(a,"Foundation (2).epub","epub")); c.execute(*ins(b,"Foundation.epub","epub"))
    check("proposed: several EPUBs per book, same filename in different books, same sha256 twice are all allowed",
          c.execute("SELECT count(*) FROM asset WHERE sha256=?",(sha,)).fetchone()[0]==3)
    check("proposed: same filename_key within one book rejected", bad(*ins(a,"FOUNDATION.EPUB","epub")))
    check("proposed: malformed sha256 / unsupported format / path in filename rejected",
          bad(*ins(a,"n.epub","epub","XYZ"*21+"0")) and bad(*ins(a,"n.mobi","mobi")) and bad(*ins(a,"d/n.epub","epub")))
    check("proposed: orphan asset rejected with foreign_keys=ON", bad(*ins(U(),"o.epub","epub")))
    c.execute("DELETE FROM book WHERE id=?",(a,))
    check("proposed: deleting a book cascades its catalog rows only (files are the caller's decision)",
          c.execute("SELECT count(*) FROM asset WHERE book_id=?",(a,)).fetchone()[0]==0 and not c.execute(credits, (a,)).fetchall()
          and c.execute(credits, (b,)).fetchall() == [(author, "author")])
    note("LIMIT: 'every book has >=1 asset' and 'sidecar_stale is set by every edit' are application invariants; no SQL constraint here enforces them and the probe does not test them")
    c.close()

def rebuild_from_sidecars(c, lib):
    """Rebuild catalog rows from books/*/metadata.json. Never skips silently: every sidecar that cannot be
    adopted becomes a finding, and the caller (user) decides. Returns findings [(folder, code, detail)]."""
    findings = []
    for mjp in sorted((lib/"books").glob("*/metadata.json")):
        folder = f"books/{mjp.parent.name}"
        try:
            m = json.loads(mjp.read_text()); bid = m["book_id"]; title = m["title"]; files = m["files"]
        except (ValueError, KeyError, TypeError) as e:
            findings.append((folder, "SIDECAR_UNREADABLE", repr(e))); continue
        if c.execute("SELECT 1 FROM book WHERE id=? OR folder_key=?", (bid, key(folder))).fetchone():
            findings.append((folder, "DUPLICATE_BOOK_OR_FOLDER", bid)); continue
        c.execute("BEGIN IMMEDIATE")
        try:
            c.execute("INSERT INTO book(id,title,folder_rel,folder_key) VALUES(?,?,?,?)", (bid, title, folder, key(folder)))
            for f in files:
                path = mjp.parent/f["filename"]
                if not path.exists():
                    findings.append((folder, "FILE_MISSING", f["filename"])); size = 0
                else:
                    size = path.stat().st_size
                    if hashlib.sha256(path.read_bytes()).hexdigest() != f["sha256"]:
                        findings.append((folder, "HASH_MISMATCH", f["filename"]))
                c.execute("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?)",
                          (f["asset_id"], bid, f["format"], None, f["filename"], key(f["filename"]), f["sha256"], size))
            c.execute("COMMIT")
        except Exception as e:
            c.execute("ROLLBACK"); findings.append((folder, "SIDECAR_INVALID", repr(e)))
    return findings

def verify_library(c, lib):
    """Read-only comparison of catalog vs sidecars vs files. Reports mismatches; changes nothing."""
    out = []
    for bid, title, folder in c.execute("SELECT id,title,folder_rel FROM book").fetchall():
        d = lib/folder; mj = d/"metadata.json"
        if not d.is_dir(): out.append((folder, "FOLDER_MISSING")); continue
        assets = {r[0]: r for r in c.execute("SELECT id,filename,sha256 FROM asset WHERE book_id=?", (bid,))}
        for aid, fn, sha in assets.values():
            if not (d/fn).exists(): out.append((folder, "FILE_MISSING", fn))
            elif hashlib.sha256((d/fn).read_bytes()).hexdigest() != sha: out.append((folder, "HASH_MISMATCH", fn))
        known = {r[1] for r in assets.values()} | {"metadata.json"}
        for extra in sorted(p.name for p in d.iterdir() if p.name not in known):
            out.append((folder, "EXTRA_FILE", extra))
        if not mj.exists(): out.append((folder, "SIDECAR_MISSING")); continue
        try: m = json.loads(mj.read_text())
        except ValueError: out.append((folder, "SIDECAR_UNREADABLE")); continue
        if m.get("book_id") != bid: out.append((folder, "SIDECAR_BOOK_ID_DIFFERS"))
        if m.get("title") != title: out.append((folder, "SIDECAR_TITLE_DIFFERS"))
        side = {f.get("asset_id"): f for f in m.get("files", [])}
        for aid in assets.keys() - side.keys(): out.append((folder, "ASSET_NOT_IN_SIDECAR", aid))
        for aid in side.keys() - assets.keys(): out.append((folder, "SIDECAR_ASSET_UNKNOWN", aid))
        for aid in assets.keys() & side.keys():
            if side[aid].get("sha256") != assets[aid][2] or side[aid].get("filename") != assets[aid][1]:
                out.append((folder, "SIDECAR_ASSET_DIFFERS", aid))
    return out

def t_sidecar(root):
    """Sidecar mismatch matrix. Detection only: repair policy is left to the user (no silent skip/overwrite)."""
    lib = root/"sc"; (lib/"books").mkdir(parents=True)
    c = connect(lib/"catalog.db"); init(c)
    def make(title, fname, content):
        bid, aid = str(uuid.uuid4()), str(uuid.uuid4()); folder = f"books/{title} [{bid.replace('-','')[:12]}]"
        (lib/folder).mkdir(); (lib/folder/fname).write_bytes(content); sha = hashlib.sha256(content).hexdigest()
        (lib/folder/"metadata.json").write_text(json.dumps({"schema_version":1,"book_id":bid,"title":title,
            "files":[{"asset_id":aid,"filename":fname,"format":"epub","sha256":sha}]}))
        c.execute("INSERT INTO book(id,title,folder_rel,folder_key) VALUES(?,?,?,?)",(bid,title,folder,key(folder)))
        c.execute("INSERT INTO asset VALUES(?,?,?,?,?,?,?,?)",(aid,bid,'epub',None,fname,key(fname),sha,len(content)))
        return bid, aid, folder
    ok = make("Clean", "Clean.epub", b"alpha")
    gone = make("Gone", "Gone.epub", b"gamma")
    check("verify_library: consistent library => no findings", verify_library(c, lib) == [])
    t = make("Titled", "Titled.epub", b"beta")
    c.execute("UPDATE book SET title='Edited in catalog' WHERE id=?", (t[0],))
    f = verify_library(c, lib)
    check("catalog edit not yet mirrored => SIDECAR_TITLE_DIFFERS reported (dirty-queue case)", (t[2],"SIDECAR_TITLE_DIFFERS") in f)
    (lib/t[2]/"Titled.epub").write_bytes(b"tampered")
    (lib/t[2]/"stray.txt").write_text("x")
    (lib/ok[2]/"Clean.epub").unlink()
    (lib/gone[2]/"Gone.epub").unlink()
    (lib/ok[2]/"metadata.json").write_text("{not json")
    f = verify_library(c, lib)
    for code, folder in (("HASH_MISMATCH",t[2]),("EXTRA_FILE",t[2]),("FILE_MISSING",gone[2]),("FILE_MISSING",ok[2]),("SIDECAR_UNREADABLE",ok[2])):
        check(f"verify_library reports {code}", any(x[0]==folder and x[1]==code for x in f))
    check("verify_library is read-only (stray file and tampered bytes untouched)", (lib/t[2]/"stray.txt").exists() and (lib/t[2]/"Titled.epub").read_bytes()==b"tampered")
    # rebuild into an empty catalog: bad sidecars must surface as findings, not vanish
    (lib/"books"/"Corrupt [000000000000]").mkdir(); (lib/"books"/"Corrupt [000000000000]"/"metadata.json").write_text("{not json")
    c.close(); c = connect(lib/"catalog2.db"); init(c)
    found = rebuild_from_sidecars(c, lib)
    codes = {x[1] for x in found}
    check("rebuild: unreadable sidecar, missing file and hash mismatch are reported, none skipped silently",
          {"SIDECAR_UNREADABLE","FILE_MISSING","HASH_MISMATCH"} <= codes, ",".join(sorted(codes)))
    check("rebuild: Titled and Gone are adopted from sidecars (Gone despite a missing file, flagged); Clean (unreadable sidecar) is not; Titled keeps its sidecar title, not the unmirrored catalog edit",
          c.execute("SELECT count(*) FROM book").fetchone()[0]==2 and c.execute("SELECT count(*) FROM book WHERE title='Edited in catalog'").fetchone()[0]==0)
    again = rebuild_from_sidecars(c, lib)
    check("rebuild twice: already-adopted folders surface as DUPLICATE_BOOK_OR_FOLDER", sum(1 for x in again if x[1]=="DUPLICATE_BOOK_OR_FOLDER")==2,
          "Titled and Gone are already adopted; Clean's sidecar stays unreadable")
    note("LIMIT: sidecar here carries book_id/title/files/sha256 only. Contributors, merges, series and tags have no sidecar field, so a rebuild loses them; layout.rs metadata_json() has no sha256 yet")
    note("LIMIT: detection codes only; no repair UI and no precedence rule beyond 'catalog authoritative, sidecar is a recovery copy'; the rebuild adopts files flagged HASH_MISMATCH/FILE_MISSING, so a real importer must ask the user")
    c.close()

CRASH_CHILD = r'''
import sqlite3, os, sys
c = sqlite3.connect(sys.argv[1], isolation_level=None); mode = sys.argv[2]
c.execute("BEGIN IMMEDIATE"); c.execute("INSERT INTO t VALUES(?)",(mode,))
if mode=="uncommitted": os._exit(9)        # hard kill, no rollback, no close
c.execute("COMMIT"); os._exit(9)           # committed, but never closed/checkpointed
'''
def t_crash(root):
    db = root/"crash.db"; c = connect(db); c.execute("PRAGMA journal_mode=WAL"); c.execute("CREATE TABLE t(x TEXT)"); c.close()
    for mode in ("uncommitted","committed"):
        subprocess.run([sys.executable,"-I","-c",CRASH_CHILD,str(db),mode])
    c = connect(db); got = [r[0] for r in c.execute("SELECT x FROM t")]
    check("process killed mid-transaction: uncommitted row absent, committed row present (WAL)", got==["committed"], str(got))
    check("integrity_check ok after kill", c.execute("PRAGMA integrity_check").fetchone()[0]=="ok"); c.close()
    note("tests process death only; power-loss durability depends on PRAGMA synchronous and was NOT tested here (see the SQLite WAL/pragma docs)")

def t_migration(root):
    db = root/"mig.db"; c = connect(db); init(c)
    add_book(c,"Dune",["Frank Herbert"],[("epub",None,"Dune.epub",b"d")])
    assert c.execute("PRAGMA user_version").fetchone()[0]==1
    def migrate_v2(c, fail=False):
        c.execute("BEGIN IMMEDIATE")
        try:
            c.execute("ALTER TABLE book ADD COLUMN sort_title TEXT")
            c.execute("UPDATE book SET sort_title=lower(title)")
            c.execute("CREATE TABLE key_meta(k TEXT PRIMARY KEY, v TEXT) STRICT")
            c.execute("INSERT INTO key_meta VALUES('key_algo','nfd-casefold-nfd/py'||?)",(sqlite3.sqlite_version,))
            if fail: raise RuntimeError("simulated failure")
            c.execute("PRAGMA user_version=2"); c.execute("COMMIT")
        except Exception:
            c.execute("ROLLBACK"); raise
    try: migrate_v2(c, fail=True)
    except RuntimeError: pass
    cols = [r[1] for r in c.execute("PRAGMA table_info(book)")]
    check("failed migration rolls back DDL + user_version (DDL is transactional)", "sort_title" not in cols and c.execute("PRAGMA user_version").fetchone()[0]==1)
    shutil.copy(db, root/"pre-v2.db")  # (db idle: WAL checkpointed on last close; here we backup via API instead below)
    migrate_v2(c)
    check("v1->v2 migration (ADD COLUMN + new table) commits atomically", c.execute("PRAGMA user_version").fetchone()[0]==2 and c.execute("SELECT sort_title FROM book").fetchone()[0]=="dune")
    c.execute("PRAGMA foreign_keys=OFF"); c.execute("BEGIN IMMEDIATE")
    c.execute("CREATE TABLE asset_new AS SELECT * FROM asset"); c.execute("DROP TABLE asset_new"); c.execute("COMMIT"); c.execute("PRAGMA foreign_keys=ON")
    check("foreign_key_check clean after migrations", c.execute("PRAGMA foreign_key_check").fetchall()==[])
    c.close()
    note("newer-schema guard: app must refuse user_version > its own (SQLite will not); backup before migrate (see below)")

def t_backup(root):
    db = root/"bk.db"; c = connect(db); init(c)
    add_book(c,"Backup Me",["A B"],[("epub",None,"b.epub",b"b")])
    # naive copy of main file only, while WAL not checkpointed
    naive = root/"naive.db"; shutil.copy(db, naive)
    n = sqlite3.connect(naive)
    try: cnt = n.execute("SELECT count(*) FROM book").fetchone()[0]
    except sqlite3.Error as e: cnt = f"error: {e}"
    n.close()
    check("naive cp of catalog.db alone in WAL mode misses un-checkpointed commits", cnt in (0, "error: no such table: book"), f"book rows in copy: {cnt}")
    api = root/"api.db"; dst = sqlite3.connect(api); c.backup(dst); dst.close()
    vac = root/"vac.db"; c.execute("VACUUM INTO ?",(str(vac),))
    for name,p in (("Connection.backup (online backup API)",api),("VACUUM INTO",vac)):
        x = sqlite3.connect(p)
        ok = x.execute("SELECT count(*) FROM book").fetchone()[0]==1 and x.execute("PRAGMA integrity_check").fetchone()[0]=="ok" \
             and x.execute("SELECT count(*) FROM search WHERE search MATCH 'backup'").fetchone()[0]==1
        x.close(); check(f"{name}: consistent copy incl. FTS while connection open", ok)
    c.execute("PRAGMA wal_checkpoint(TRUNCATE)"); c.close()
    note("catalog + files backup is not one atomic snapshot: back up catalog first via API/VACUUM INTO, then files; restore verifies sha256 per asset and reports mismatches")

def t_concurrency(root):
    db = root/"cc.db"; w = connect(db); init(w); r = connect(db)
    add_book(w,"One",["X Y"],[("epub",None,"1.epub",b"1")])
    w.execute("BEGIN IMMEDIATE"); w.execute("UPDATE book SET title='One!' WHERE title='One'")
    seen = r.execute("SELECT title FROM book").fetchone()[0]
    check("WAL: reader is not blocked by open writer and sees last committed state", seen=="One")
    r2 = connect(db); r2.execute("PRAGMA busy_timeout=50")
    try: r2.execute("BEGIN IMMEDIATE"); second=False
    except sqlite3.OperationalError as e: second="locked" in str(e)
    check("second writer gets 'database is locked' (single-writer model)", second)
    w.execute("ROLLBACK"); [x.close() for x in (w,r,r2)]

def main():
    root = Path(tempfile.mkdtemp(prefix="hanni-probe-"))
    print("sqlite", sqlite3.sqlite_version, "python", sys.version.split()[0])
    try:
        mem = connect(":memory:"); init(mem, wal=False)
        t_identity(mem); t_paths(mem); t_hash_dups(mem); t_fts(mem)
        check("foreign_key_check clean", mem.execute("PRAGMA foreign_key_check").fetchall()==[])
        mem2 = sqlite3.connect(":memory:");
        mem2.execute("CREATE TABLE p(id TEXT PRIMARY KEY) STRICT"); mem2.execute("CREATE TABLE c(p TEXT REFERENCES p(id)) STRICT")
        mem2.execute("INSERT INTO c VALUES('ghost')")  # FK pragma OFF on this connection
        orphans = mem2.execute("PRAGMA foreign_key_check").fetchall()
        check("foreign keys are OFF by default (orphan insert succeeded, foreign_key_check sees it) - must PRAGMA per connection",
              mem2.execute("PRAGMA foreign_keys").fetchone()[0]==0 and len(orphans)==1)
        mem2.execute("CREATE TABLE s(x INTEGER) STRICT")
        try:
            mem2.execute("INSERT INTO s VALUES('abc')")
            strict = False
        except sqlite3.IntegrityError as error:
            strict = error.sqlite_errorcode == 3091  # SQLITE_CONSTRAINT_DATATYPE
        check("STRICT table rejects 'abc' in INTEGER column", strict)
        t_proposed(); t_recovery(root); t_sidecar(root); t_crash(root); t_migration(root); t_backup(root); t_concurrency(root)
    finally:
        shutil.rmtree(root, ignore_errors=True)
    print(f"\n{sum(results)}/{len(results)} checks passed"); return 0 if all(results) else 1

if __name__=="__main__": sys.exit(main())
