use exact_plan::Value;
use exact_windows::{Answer, Calls, Sources};
use exact_windows_form::SelectedNote;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
};

#[cfg(test)]
#[path = "../tests/desktop/collection.rs"]
mod tests;

struct Selection {
    source: Option<Source>,
    picked: Arc<mpsc::Sender<Picked>>,
}

enum Source {
    Files(Vec<PathBuf>),
    Folder(PathBuf),
    Filtered(Names),
    Restored(Names),
    Search(Search),
}

struct Picked {
    notes: Vec<SelectedNote>,
    names: Option<Names>,
    can_create: bool,
    search: Option<Search>,
}

struct Search {
    list: Names,
    phrase: String,
    next: usize,
}

impl Picked {
    fn search(self, choice: &str) -> Option<Source> {
        let list = if let Some(search) = self.search {
            match choice {
                "all" => return Some(Source::Restored(search.list)),
                "continue" if search.next < search.list.entries.len() => {
                    return Some(Source::Search(search))
                }
                _ => search.list,
            }
        } else {
            let list = self.names?;
            if choice == "all" {
                return list.restore();
            }
            list
        };
        let phrase = choice.strip_prefix("scan:")?;
        if list.all.is_some()
            || list.entries.len() <= 32
            || !fits(&list.entries)
            || phrase.is_empty()
            || phrase.contains('\0')
            || phrase.encode_utf16().count() > 128
        {
            return None;
        }
        Some(Source::Search(Search {
            list,
            phrase: phrase.into(),
            next: 0,
        }))
    }
}

pub(super) struct Names {
    entries: Vec<String>,
    all: Option<Vec<String>>,
    path: PathBuf,
    open: Box<dyn Fn(&str) -> io::Result<std::fs::File> + Send + std::panic::UnwindSafe>,
}

impl Names {
    fn index(&self, choice: &str) -> Option<usize> {
        let i = choice.strip_prefix("name:")?.parse().ok()?;
        (i < self.entries.len() && choice == format!("name:{i}")).then_some(i)
    }

    fn filter(mut self, choice: &str) -> Option<Self> {
        if self.entries.len() <= 32 || choice.len() > "inside:".len() + 32 * "name:8191,".len() {
            return None;
        }
        let mut entries = Vec::new();
        let mut previous = None;
        for key in choice.strip_prefix("inside:")?.split(',') {
            let index = self.index(key)?;
            if entries.len() == 32 || previous.is_some_and(|p| p >= index) {
                return None;
            }
            entries.push(self.entries[index].clone());
            previous = Some(index);
        }
        self.all = Some(std::mem::replace(&mut self.entries, entries));
        Some(self)
    }

    fn restore(mut self) -> Option<Source> {
        self.entries = self.all.take()?;
        Some(Source::Restored(self))
    }

    pub(super) fn choose(&self, choice: &str) -> io::Result<SelectedNote> {
        let name = self
            .index(choice)
            .map(|i| &self.entries[i])
            .ok_or_else(|| io::Error::other("Choose a name from this folder."))?;
        SelectedNote::for_edit(&self.path.join(name), (self.open)(name)?)
    }
}

#[cfg(windows)]
pub(super) fn choose(folder: bool) -> Result<Option<crate::files::Document>, String> {
    use crate::files::Document;
    let paths = if folder {
        exact_windows::choose(
            "Choose a folder to read up to 32 Markdown notes or list names in larger folders",
            None,
        )
    } else {
        exact_windows::choose(
            "Find in up to 32 notes in one folder",
            Some(("Markdown", "*.md")),
        )
    }
    .map_err(|e| e.to_string())?;
    if paths.is_empty() {
        return Ok(None);
    }
    let mut source = if folder {
        if paths.len() != 1 {
            return Err("Choose one folder.".into());
        }
        Source::Folder(paths[0].clone())
    } else {
        Source::Files(paths)
    };
    loop {
        let plan =
            exact_plan::Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/search.plan")))
                .map_err(|e| format!("Cannot load Notes search: {e:?}"))?;
        let (tx, rx) = mpsc::channel();
        let directory = match &source {
            Source::Folder(dir) => Some(dir.clone()),
            Source::Restored(list) => Some(list.path.clone()),
            _ => None,
        };
        let files = Selection {
            source: Some(source),
            picked: Arc::new(tx),
        };
        let Some(choice) = exact_windows::run_picker(plan, files, "accepted")? else {
            return Ok(None);
        };
        let Ok(picked) = rx.try_recv() else {
            return Err("The selection is no longer available.".into());
        };
        if matches!(choice.as_str(), "all" | "continue") || choice.starts_with("scan:") {
            source = picked
                .search(&choice)
                .ok_or("Choose a group from this folder first.")?;
            continue;
        }
        if directory.is_some() && choice.starts_with("inside:") {
            let names = picked
                .names
                .and_then(|n| n.filter(&choice))
                .ok_or("Choose up to 32 names from this folder.")?;
            source = Source::Filtered(names);
            continue;
        }
        if directory.is_some() && picked.notes.is_empty() && choice == "files" {
            return choose(false);
        }
        if let Some(dir) = directory.filter(|_| picked.can_create && choice == "new") {
            return crate::files::new_note(Default::default(), Some(&dir));
        }
        if let Some(names) = picked.names.filter(|_| choice.starts_with("name:")) {
            return Ok(Some(Document::Named(names, choice)));
        }
        let (note, caret) =
            resolve(picked.notes, &choice).ok_or("Choose a note from this search.")?;
        return Ok(Some(Document::Selected(note, caret)));
    }
}

fn resolve(notes: Vec<SelectedNote>, choice: &str) -> Option<(SelectedNote, usize)> {
    let (id, position) = choice.split_once(':')?;
    let note = notes.into_iter().nth(id.parse().ok()?)?;
    // Contract searches lowercase text. Count its UTF-16 units back to
    // the original scalar, including matches inside expansions such as İ.
    let mut remaining = position.parse::<usize>().ok()?;
    let mut caret = 0;
    for ch in note.text().chars() {
        for lower in ch.to_lowercase() {
            if remaining == 0 {
                return Some((note, caret));
            }
            remaining = remaining.checked_sub(lower.len_utf16())?;
        }
        caret += ch.len_utf16();
    }
    (remaining == 0).then_some((note, caret))
}

impl Sources for Selection {
    const NAMES: &'static [&'static str] = &["selectedNotes"];
    const SINGLE_INPUT: bool = true;
    const COMMAND_BUTTONS: bool = true;
    const SCROLL_BUTTONS: bool = true;
    const PICKER_SHORTCUT: Option<&'static (char, &'static str)> = Some(&('n', "new"));
}

impl Calls for Selection {
    fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
        let Some(source) = self
            .source
            .take()
            .filter(|_| name == "selectedNotes" && args.is_empty())
        else {
            return answer.give(Err("Choose notes first.".into()));
        };
        // Closing the picker drops the only strong reference between opens.
        let picked = Arc::downgrade(&self.picked);
        // Dropping the answer also wakes the window if the thread cannot start.
        let _ = std::thread::Builder::new().spawn(move || {
            let mut notes = Vec::new();
            let mut names = None;
            let mut rows = Vec::new();
            let row = |id: String, name: &str, body: &str| {
                Value::record(vec![id.into(), name.into(), body.into()])
            };
            let fresh = matches!(source, Source::Folder(_));
            let folder = fresh || matches!(source, Source::Restored(_));
            let filtered = matches!(source, Source::Filtered(_) | Source::Search(_));
            let mut search = None;
            let mut start = 0;
            let mut skipped = 0;
            let (count, listing) = match source {
                Source::Folder(path) => {
                    let Ok(list) = notebook(&path) else {
                        return answer.give(Err("Could not list the entire local folder.".into()));
                    };
                    (list.entries.len(), Some(list))
                }
                Source::Filtered(list) | Source::Restored(list) => (list.entries.len(), Some(list)),
                Source::Search(mut pass) => {
                    start = pass.next;
                    // Lowercase the whole body as Contract does, including final sigma.
                    let needle = pass.phrase.to_lowercase();
                    let list = &pass.list;
                    for name in list.entries.iter().skip(start).take(1024) {
                        if picked.strong_count() == 0 {
                            return;
                        }
                        pass.next += 1;
                        let opened = (list.open)(name)
                            .and_then(|file| SelectedNote::snapshot(&list.path.join(name), file));
                        let Ok(note) = opened else {
                            skipped += 1;
                            continue;
                        };
                        if note.text().to_lowercase().contains(&needle) {
                            rows.push(row(notes.len().to_string(), name, note.text()));
                            notes.push(note);
                            if notes.len() == 32 {
                                break;
                            }
                        }
                    }
                    search = Some(pass);
                    (notes.len(), None)
                }
                Source::Files(paths) => {
                    if paths.is_empty()
                        || paths.len() > 32
                        || paths.iter().any(|p| p.parent() != paths[0].parent())
                    {
                        return answer.give(Err("Choose up to 32 notes from one folder.".into()));
                    }
                    for path in &paths {
                        if picked.strong_count() == 0 {
                            return;
                        }
                        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        if let Ok(note) = SelectedNote::read(path) {
                            rows.push(row(notes.len().to_string(), name, note.text()));
                            notes.push(note);
                        }
                    }
                    (paths.len(), None)
                }
            };
            if let Some(mut list) = listing {
                if count > 32 && !fits(&list.entries) {
                    list.entries.clear();
                }
                #[cfg(windows)]
                if fresh {
                    exact_windows::sort_file_names(&mut list.entries);
                }
                if count <= 32 {
                    for name in std::mem::take(&mut list.entries) {
                        if picked.strong_count() == 0 {
                            return;
                        }
                        let Ok(file) = (list.open)(&name) else {
                            continue;
                        };
                        let Ok(info) = file.metadata() else { continue };
                        if info.len() <= SelectedNote::SEARCH_BYTES {
                            if let Ok(note) = SelectedNote::snapshot(&list.path.join(&name), file) {
                                rows.push(row(notes.len().to_string(), &name, note.text()));
                                notes.push(note);
                            }
                        } else if info.len() <= exact_windows_form::DOCUMENT_BYTES {
                            rows.push(row(format!("name:{}", list.entries.len()), &name, ""));
                            list.entries.push(name);
                        }
                    }
                } else {
                    for (i, name) in list.entries.iter().enumerate() {
                        rows.push(row(format!("name:{i}"), name, ""));
                    }
                }
                if list.all.is_some() || !list.entries.is_empty() {
                    names = Some(list);
                }
            }
            let names_only = count > 32;
            if !names_only {
                skipped += count - rows.len();
            }
            let mut result = vec![
                Value::list(rows),
                Value::Number(skipped as f64),
                Value::Bool(folder),
                Value::Bool(names_only),
                Value::Bool(filtered),
            ];
            let (term, end, total) = search.as_ref().map_or(("", 0, 0), |s| {
                (s.phrase.as_str(), s.next, s.list.entries.len())
            });
            result.extend([
                term.into(),
                Value::Number(start as f64),
                Value::Number(end as f64),
                Value::Number(total as f64),
            ]);
            let selection = Picked {
                notes,
                names,
                can_create: folder && count < 32,
                search,
            };
            if picked
                .upgrade()
                .is_some_and(|tx| tx.send(selection).is_ok())
            {
                answer.give(Ok(Value::record(result)));
            }
        });
    }
}

fn fits(names: &[String]) -> bool {
    names.len() <= 8192 && names.iter().map(|s| s.len() + 4).sum::<usize>() <= 1 << 20
}

fn notebook(path: &Path) -> io::Result<Names> {
    #[cfg(windows)]
    let (mut names, open) = {
        use exact_fs::documents::{local_names, open_local_child, open_local_directory};
        let root = open_local_directory(path)?;
        (local_names(&root)?, move |name: &str| {
            open_local_child(&root, name)
        })
    };
    #[cfg(not(windows))]
    let (mut names, open) = tests::folder_files(path)?;

    names.retain(|n| {
        Path::new(n)
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("md"))
    });
    Ok(Names {
        entries: names,
        all: None,
        path: path.to_owned(),
        open: Box::new(open),
    })
}
