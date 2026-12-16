//! Development harness for the local catalog. Every command opens and closes it.
use hanni_desktop::catalog::{Catalog, ImportOutcome};
use std::{env, ffi::OsString, path::Path, process::ExitCode};

fn run(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let [root, command, rest @ ..] = args else {
        return Err("Specify a library folder and command.".into());
    };
    let root = Path::new(root);
    let text = |index: usize| rest[index].to_str().ok_or("Expected Unicode text.");
    match (command.to_str(), rest.len()) {
        (Some("import"), 1) => {
            let mut catalog = Catalog::open(root)?;
            let plan = catalog.plan_import(Path::new(&rest[0]))?;
            match catalog.commit_import(plan)? {
                ImportOutcome::Imported(id) => println!("Imported: {id}"),
                ImportOutcome::Duplicate(id) => {
                    println!("Already in catalog: {id}. Nothing added.")
                }
            }
        }
        (Some("search"), 0..=1) => {
            let query = if rest.is_empty() { "" } else { text(0)? };
            for book in Catalog::open(root)?.search(query)? {
                println!("{}\t{:?}", book.id, book.title);
            }
        }
        (Some("rename"), 2) => Catalog::open(root)?.rename(text(0)?, text(1)?)?,
        (Some("credit"), 3) => {
            let id = Catalog::open(root)?.add_contributor(text(0)?, text(2)?, text(1)?)?;
            println!("Contributor: {id}");
        }
        (Some("link"), 3) => Catalog::open(root)?.credit_existing(text(0)?, text(2)?, text(1)?)?,
        _ => return Err("Unknown command or wrong number of arguments.".into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run(&env::args_os().skip(1).collect::<Vec<_>>()) {
        eprintln!(
            "{error}\nUsage: catalog <library> <command>\n  import <book>\n  search [text]\n  rename <book-id> <title>\n  credit <book-id> <role> <name>\n  link <book-id> <role> <contributor-id>"
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
