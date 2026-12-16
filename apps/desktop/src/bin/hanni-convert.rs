//! Offline, headless conversion CLI (M5.4) for testing the advanced conversion pipeline.
//! No network access. See docs/conversion-cli.md.
use hanni_desktop::catalog::{
    Catalog,
    advanced::{PROFILES, Request, targets},
    plates,
};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::AtomicBool,
};

type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

const USAGE: &str = "hanni-convert: offline conversion tester

USAGE: hanni-convert [--library DIR] [--json] <command> [args]

Library: --library DIR, else $HANNI_LIBRARY, else ./library

COMMANDS
  import FILE                        add a verified original and apply import rules
  books                              list books
  assets BOOK                        list assets of a book
  routes FROM                        list target formats for a source format
  profiles                           list device profiles
  preview BOOK --target T [OPTS]     prepare only; print the before/after quality report
  convert BOOK --target T [OPTS]     prepare and publish a derivative; prints the asset ID
  batch enqueue --target T [OPTS] BOOK...   queue conversions
  batch run [--limit N]              recover, then run pending jobs until none remain
  queue list                         show queue
  queue pause|resume|cancel|retry|clear [ID]   control one job (or all without ID)
  rules list                         show auto-conversion rules
  rules set FROM TARGET [OPTS]       set a rule
  rules disable FROM                 disable a rule
  remove BOOK ASSET --confirm ASSET  delete a derivative (originals are refused)
  cbz DIR --out FILE.cbz [OPTS]      images folder -> CBZ

OPTS (preview/convert/enqueue/rules set/cbz)
  --source ASSET_ID                  source asset (default: the book's choice)
  --profile ID                       sets options.profile
  --settings FILE.json               JSON options object (or {\"options\":{..}})
  --option KEY=VALUE                 repeatable; VALUE parsed as JSON, else string
";

#[derive(Default)]
struct Opts {
    library: Option<PathBuf>,
    json: bool,
    target: Option<String>,
    source: Option<String>,
    out: Option<PathBuf>,
    confirm: Option<String>,
    limit: Option<usize>,
    options: serde_json::Map<String, Value>,
    pos: Vec<String>,
}

fn parse(args: Vec<String>) -> Res<Opts> {
    let mut o = Opts::default();
    let mut it = args.into_iter();
    let val = |it: &mut std::vec::IntoIter<String>, k: &str| {
        it.next().ok_or_else(|| format!("{k} needs a value"))
    };
    while let Some(a) = it.next() {
        match a.as_str() {
            "--library" => o.library = Some(val(&mut it, &a)?.into()),
            "--json" => o.json = true,
            "--target" => o.target = Some(val(&mut it, &a)?),
            "--source" => o.source = Some(val(&mut it, &a)?),
            "--out" => o.out = Some(val(&mut it, &a)?.into()),
            "--confirm" => o.confirm = Some(val(&mut it, &a)?),
            "--limit" => o.limit = Some(val(&mut it, &a)?.parse().map_err(err)?),
            "--profile" => {
                let p = val(&mut it, &a)?;
                if !PROFILES.iter().any(|x| x.0 == p) {
                    return Err(format!("unknown profile '{p}'; see `profiles`"));
                }
                o.options.insert("profile".into(), Value::String(p));
            }
            "--settings" => {
                let path = val(&mut it, &a)?;
                let text = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                let v: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
                let v = match v {
                    Value::Object(mut m) => match m.remove("options") {
                        Some(Value::Object(inner)) => inner,
                        Some(_) => return Err(format!("{path}: \"options\" must be an object")),
                        None => m,
                    },
                    _ => return Err(format!("{path}: settings must be a JSON object")),
                };
                for (k, v) in v {
                    o.options.insert(k, v);
                }
            }
            "--option" => {
                let kv = val(&mut it, &a)?;
                let (k, v) = kv.split_once('=').ok_or("--option needs KEY=VALUE")?;
                let v = serde_json::from_str(v).unwrap_or_else(|_| Value::String(v.into()));
                o.options.insert(k.into(), v);
            }
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => o.pos.push(a),
        }
    }
    Ok(o)
}

impl Opts {
    fn options(&self) -> Value {
        Value::Object(self.options.clone())
    }
    fn request(&self, book: &str) -> Res<Request> {
        Ok(Request {
            book: book.into(),
            source: self.source.clone(),
            target: self.target.clone().ok_or("--target is required")?,
            options: self.options(),
        })
    }
    fn arg(&self, i: usize, what: &str) -> Res<&str> {
        self.pos
            .get(i)
            .map(String::as_str)
            .ok_or_else(|| format!("missing {what}"))
    }
}

fn open(o: &Opts) -> Res<Catalog> {
    let root = o
        .library
        .clone()
        .or_else(|| env::var_os("HANNI_LIBRARY").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("library"));
    Catalog::open(&root).map_err(|e| format!("cannot open library {}: {e}", root.display()))
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }
    match parse(args).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.is_empty() => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(o: Opts) -> Res<()> {
    let cmd = o.arg(0, "command")?.to_string();
    match cmd.as_str() {
        "help" => Err(String::new()),
        "profiles" => {
            if o.json {
                print_json(&Value::Array(
                    PROFILES
                        .iter()
                        .map(|p| json!({"id":p.0,"label":p.1,"extension":p.2,"width":p.3,"height":p.4,"gray":p.5}))
                        .collect(),
                ));
            } else {
                for p in PROFILES {
                    println!(
                        "{}\t{}\t.{}\t{}x{}\t{}",
                        p.0,
                        p.1,
                        p.2,
                        p.3,
                        p.4,
                        if p.5 { "gray" } else { "color" }
                    );
                }
            }
            Ok(())
        }
        "routes" => {
            let from = o.arg(1, "FROM format")?;
            let t = targets(from);
            if o.json {
                print_json(&json!(t));
            } else if t.is_empty() {
                println!("no targets for {from}");
            } else {
                for x in t {
                    println!("{from} -> {x}");
                }
            }
            Ok(())
        }
        "cbz" => {
            let dir = Path::new(o.arg(1, "DIR")?);
            let out = o.out.clone().ok_or("--out FILE.cbz is required")?;
            if out.exists() {
                return Err(format!(
                    "{} already exists; refusing to overwrite",
                    out.display()
                ));
            }
            let cancel = AtomicBool::new(false);
            let bytes = plates::folder(dir, &o.options(), &cancel).map_err(err)?;
            use std::io::Write;
            let mut tmp = tempfile::NamedTempFile::new_in(
                out.parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new(".")),
            )
            .map_err(err)?;
            tmp.write_all(&bytes).map_err(err)?;
            tmp.persist_noclobber(&out).map_err(err)?;
            println!("wrote {} ({} bytes)", out.display(), bytes.len());
            Ok(())
        }
        "import" => {
            use hanni_desktop::catalog::ImportOutcome;
            let mut c = open(&o)?;
            let plan = c.plan_import(Path::new(o.arg(1, "FILE")?)).map_err(err)?;
            let (id, added) = match c.commit_import(plan).map_err(err)? {
                ImportOutcome::Imported(id) => {
                    c.auto_enqueue(&id).map_err(err)?;
                    (id, true)
                }
                ImportOutcome::Duplicate(id) => (id, false),
            };
            if o.json {
                print_json(&json!({"id":id,"added":added}));
            } else {
                println!("{id}")
            }
            Ok(())
        }
        "books" => {
            let c = open(&o)?;
            let books = c.library_books().map_err(err)?;
            if o.json {
                print_json(&Value::Array(
                    books
                        .iter()
                        .map(|b| json!({"id":b.id,"title":b.title,"author":b.author}))
                        .collect(),
                ));
            } else {
                for b in books {
                    println!("{}\t{}\t{}", b.id, b.title, b.author);
                }
            }
            Ok(())
        }
        "assets" => {
            let c = open(&o)?;
            let a = c.formats(o.arg(1, "BOOK")?).map_err(err)?;
            if o.json {
                print_json(&Value::Array(
                    a.iter()
                        .map(|x| json!({"id":x.id,"format":x.format,"size":x.size,"original":x.original,"info":x.info}))
                        .collect(),
                ));
            } else {
                for x in a {
                    println!(
                        "{}\t{}\t{} bytes\t{}",
                        x.id,
                        x.format,
                        x.size,
                        if x.original { "original" } else { "derivative" }
                    );
                    if let Some(i) = x.info {
                        println!("  info: {i}");
                    }
                }
            }
            Ok(())
        }
        "preview" | "convert" => {
            let mut c = open(&o)?;
            let req = o.request(o.arg(1, "BOOK")?)?;
            let cancel = AtomicBool::new(false);
            let prepared = c.prepare(&req, &cancel).map_err(err)?;
            let mut report =
                json!({"before":prepared.before,"after":prepared.after,"changes":prepared.changes});
            if cmd == "preview" {
                print_json(&report);
                if !o.json {
                    println!("(preview only; nothing was written)");
                }
            } else {
                let id = c.publish(prepared, &cancel).map_err(err)?;
                if o.json {
                    report["asset"] = json!(id);
                    print_json(&report);
                } else {
                    println!("published asset {id}");
                }
            }
            Ok(())
        }
        "batch" => {
            let c = open(&o)?;
            match o.arg(1, "enqueue|run")? {
                "enqueue" => {
                    let reqs = o.pos[2..]
                        .iter()
                        .map(|b| o.request(b))
                        .collect::<Res<Vec<_>>>()?;
                    if reqs.is_empty() {
                        return Err("give at least one BOOK".into());
                    }
                    let n = c.enqueue(&reqs).map_err(err)?;
                    println!("enqueued {n} job(s)");
                    Ok(())
                }
                "run" => run_pending(c, &o),
                x => Err(format!("unknown batch command '{x}'")),
            }
        }
        "queue" => {
            let c = open(&o)?;
            match o.arg(1, "list|pause|resume|cancel|retry|clear")? {
                "list" => {
                    let jobs = c.jobs().map_err(err)?;
                    if o.json {
                        print_json(&Value::Array(
                            jobs.iter()
                                .map(|j| json!({"id":j.id,"state":j.state,"message":j.message,"title":j.title,"request":j.request}))
                                .collect(),
                        ));
                    } else {
                        for j in jobs {
                            println!(
                                "{}\t{}\t{}\t{} -> {}\t{}",
                                j.id, j.state, j.title, j.request.book, j.request.target, j.message
                            );
                        }
                    }
                    Ok(())
                }
                a @ ("pause" | "resume" | "cancel" | "retry" | "clear") => {
                    let id = o.pos.get(2).map(String::as_str);
                    c.control(id, a).map_err(err)?;
                    println!("{a}: {}", id.unwrap_or("all jobs"));
                    Ok(())
                }
                x => Err(format!("unknown queue command '{x}'")),
            }
        }
        "rules" => {
            let c = open(&o)?;
            match o.arg(1, "list|set|disable")? {
                "list" => {
                    let rules = c.rules().map_err(err)?;
                    if o.json {
                        print_json(&Value::Array(
                            rules
                                .iter()
                                .map(|(f, t, op)| json!({"from":f,"target":t,"options":op}))
                                .collect(),
                        ));
                    } else {
                        for (f, t, op) in rules {
                            println!("{f} -> {t}\t{op}");
                        }
                    }
                    Ok(())
                }
                "set" => {
                    let (from, target) = (o.arg(2, "FROM")?, o.arg(3, "TARGET")?);
                    if target.is_empty() {
                        return Err("TARGET must not be empty; use `rules disable`".into());
                    }
                    c.set_rule(from, target, &o.options()).map_err(err)?;
                    println!("rule {from} -> {target} set");
                    Ok(())
                }
                "disable" => {
                    let from = o.arg(2, "FROM")?;
                    c.set_rule(from, "", &json!({})).map_err(err)?;
                    println!("rule for {from} disabled");
                    Ok(())
                }
                x => Err(format!("unknown rules command '{x}'")),
            }
        }
        "remove" => {
            let mut c = open(&o)?;
            let (book, asset) = (o.arg(1, "BOOK")?, o.arg(2, "ASSET")?);
            if o.confirm.as_deref() != Some(asset) {
                return Err(format!(
                    "refusing to delete: pass --confirm {asset} to confirm removal"
                ));
            }
            let assets = c.formats(book).map_err(err)?;
            let a = assets
                .iter()
                .find(|a| a.id == asset)
                .ok_or_else(|| format!("asset {asset} not found in book {book}"))?;
            if a.original {
                return Err("refusing to remove an original asset; only derivatives".into());
            }
            c.remove_format(book, asset).map_err(err)?;
            println!("removed derivative {asset}");
            Ok(())
        }
        x => Err(format!("unknown command '{x}'; try --help")),
    }
}

fn run_pending(mut c: Catalog, o: &Opts) -> Res<()> {
    c.recover_jobs().map_err(err)?;
    let cancel = AtomicBool::new(false);
    let (mut done, mut failed) = (0usize, 0usize);
    while o.limit.is_none_or(|l| done + failed < l) {
        let Some(job) = c.next_job().map_err(err)? else {
            break;
        };
        let outcome = c.run_job(&job, &cancel).map_err(err);
        match &outcome {
            Ok(id) => {
                println!("{}\tok\t{} -> asset {id}", job.id, job.title);
                done += 1;
            }
            Err(m) => {
                c.finish_job(&job.id, Err(m.as_str())).map_err(err)?;
                println!("{}\tfailed\t{}: {m}", job.id, job.title);
                failed += 1;
            }
        }
    }
    println!("{done} succeeded, {failed} failed");
    if failed > 0 {
        Err(format!("{failed} job(s) failed"))
    } else {
        Ok(())
    }
}
