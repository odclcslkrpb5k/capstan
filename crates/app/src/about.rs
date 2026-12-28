//! What is known of the film, in a window of its own.

use std::path::Path;

use capstan_keeper::Why;
use paranoid_ui::{
    Button, Id, Label, Menu, MenuItem, Offer, Panel, Rect, Size, Table, TableCell, TableColumn,
    TableData, Ui, UiError, WindowId,
};

use crate::words;

/// The size it opens in: for some 25 rows, and lines of some 80 letters.
const ROOM: Size = Size::new(760, 620);

/// So many letters of a value are in one row, and the others in those below it.
const LINE: usize = 90;

/// More rows than any film has that means well.
const MOST: usize = 20_000;

/// A name and a value. A heading has no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    name: String,
    value: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Facts(Vec<Row>);

impl Facts {
    /// `told` is as [`capstan_keeper::about`] has it.
    pub(crate) fn new(film: &Path, told: Result<&str, Why>) -> Self {
        let mut own = Self::default();
        own.head("File");
        own.row("Name", &words::name(film));
        if let Some(folder) = film.parent().filter(|own| !own.as_os_str().is_empty()) {
            own.row("Folder", &words::harmless(&folder.to_string_lossy()));
        }
        match told {
            Ok(text) => {
                for line in text.lines().take(MOST) {
                    match line.split_once('\t') {
                        Some((name, value)) => {
                            own.row(&words::harmless(name), &words::harmless(value));
                        }
                        None => own.head(&words::harmless(line)),
                    }
                }
            }
            Err(why) => own.row("No more is known", words::why(why)),
        }
        own
    }

    fn head(&mut self, name: &str) {
        self.0.push(Row { name: name.to_owned(), value: None });
    }

    /// Long values are broken between words, where there are any.
    fn row(&mut self, name: &str, value: &str) {
        let mut name = name.to_owned();
        let mut line = String::new();
        let mut long = 0_usize;
        for word in value.split_inclusive(' ') {
            for letter in word.chars() {
                let is_full = long >= LINE
                    || (long > 0
                        && line.ends_with(' ')
                        && long.saturating_add(word.chars().count()) > LINE);
                if is_full {
                    self.0.push(Row {
                        name: std::mem::take(&mut name),
                        value: Some(std::mem::take(&mut line)),
                    });
                    long = 0;
                }
                line.push(letter);
                long = long.saturating_add(1);
            }
        }
        self.0.push(Row { name, value: Some(line) });
    }

    /// Whether something begins in a row, and does not go on from the one above.
    fn begins(&self, row: usize) -> bool {
        self.0.get(row).is_none_or(|own| own.value.is_none() || !own.name.is_empty())
    }

    /// What the rows that it `has` say, for the clipboard: the value alone if that is all that was chosen, or else each with its name. A heading that is chosen
    /// alone stands for all that is under it.
    fn text(&self, has: impl Fn(usize) -> bool) -> String {
        // Of a value in several rows any one stands for it.
        let mut all: Vec<(&Row, String)> = Vec::new();
        let mut is_wanted = Vec::new();
        for (number, row) in self.0.iter().enumerate() {
            let value = row.value.as_deref().unwrap_or_default();
            if !self.begins(number)
                && let (Some((_, before)), Some(is_before)) = (all.last_mut(), is_wanted.last_mut())
            {
                before.push_str(value);
                *is_before |= has(number);
            } else {
                all.push((row, value.to_owned()));
                is_wanted.push(has(number));
            }
        }
        let is_head = |own: &(&Row, String)| own.0.value.is_none();
        let mut wanted = is_wanted.iter().enumerate().filter(|own| *own.1).map(|own| own.0);
        if let (Some(only), None) = (wanted.next(), wanted.next()) {
            let own = all.get(only);
            if let Some((_, value)) = own.filter(|own| !is_head(own)) {
                return value.clone();
            }
            let under = all.iter().skip(only.saturating_add(1)).take_while(|own| !is_head(own));
            return lines(own.into_iter().chain(under));
        }
        lines(all.iter().zip(is_wanted).filter(|own| own.1).map(|own| own.0))
    }
}

/// Each on a line of its own, and an empty one before each heading but the first.
fn lines<'a>(all: impl Iterator<Item = &'a (&'a Row, String)>) -> String {
    let mut text = String::new();
    for (row, value) in all {
        if row.value.is_some() {
            text.push_str(&row.name);
            text.push_str(": ");
            text.push_str(value);
        } else {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&row.name);
        }
        text.push('\n');
    }
    text
}

impl TableData for Facts {
    fn rows(&self) -> usize {
        self.0.len()
    }

    fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
        match (self.0.get(row), column) {
            (Some(Row { name, value: None }), 0) => TableCell::new(name.as_str()).bold(),
            (Some(Row { name, .. }), 0) => TableCell::new(name.as_str()).dim(),
            (Some(Row { value: Some(value), .. }), _) => value.as_str().into(),
            _ => TableCell::default(),
        }
    }
}

/// The window with what is known of the film.
#[derive(Debug, Default)]
pub(crate) enum Page<M> {
    #[default]
    Closed,
    /// It was asked for, and somebody looks.
    Coming,
    Open(WindowId, Sheet<M>),
}

/// What is in the window.
#[derive(Debug)]
pub(crate) struct Sheet<M> {
    table: Id<Table<Facts, M>>,
    /// What was copied last.
    said: Id<Label>,
}

// Derived, they would want the same of the messages.
impl<M> Clone for Sheet<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for Sheet<M> {}

/// `copy` is the message to have copied what is chosen, or else all, and `menu` that to open the menu of a row, which is there.
pub(crate) fn build<M: Clone + 'static>(
    ui: &mut Ui<M>,
    facts: Facts,
    copy: impl Fn(bool) -> M,
    menu: impl Fn(Rect) -> M + 'static,
) -> Result<Sheet<M>, UiError> {
    ui.set_margin(0);
    let columns = vec![TableColumn::new("Name"), TableColumn::new("Value").grows()];
    let table = Table::new(columns, facts).without_headings().several();
    let table = table.on_menu(move |_, part| menu(part));
    let table = ui.add_view(ui.root(), table, ROOM)?;
    let below = ui.add(ui.root(), Panel::raised())?;
    let row = ui.add(below, paranoid_ui::Row::new())?;
    ui.add(row, Button::new("Copy", copy(false)))?;
    ui.add(row, Button::new("Copy all", copy(true)))?;
    let hint = "Ctrl+C copies what is selected: a row, several, or all that is under a heading";
    let said = ui.add_expanding(row, Label::new(hint).dim().shortened(200))?;
    // The keys stay with the rows.
    ui.keep_from_keyboard(below)?;
    ui.focus(table)?;
    Ok(Sheet { table, said })
}

/// Opens the menu of the row that is there, and chosen by then.
pub(crate) fn open_menu<M: Clone + 'static>(
    ui: &mut Ui<M>,
    sheet: Sheet<M>,
    part: Rect,
    copy: impl Fn(bool) -> M,
) -> Result<(), UiError> {
    let chosen = MenuItem::new("Copy", copy(false)).shortcut("Ctrl+C");
    let menu = Menu::new().item(chosen).item(MenuItem::new("Copy all", copy(true)));
    ui.open_menu_by(sheet.table, Some(part), menu)
}

/// Puts what is chosen on the clipboard, or all, and says so.
pub(crate) fn copy<M: Clone + 'static>(
    ui: &mut Ui<M>,
    sheet: Sheet<M>,
    is_all: bool,
) -> Result<(), UiError> {
    let table = ui.view(sheet.table)?;
    let facts = table.data();
    let chosen = table.chosen();
    let text = facts.text(|row| is_all || chosen.iter().any(|own| own.contains(&row)));
    if text.is_empty() {
        return Ok(());
    }
    let count = text.lines().count();
    let said = if count > 1 { format!("Copied {count} lines") } else { format!("Copied: {text}") };
    ui.copy(Offer::new().text(text));
    ui.set_text(sheet.said, &said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(own: &Facts) -> Vec<(&str, Option<&str>)> {
        own.0.iter().map(|own| (own.name.as_str(), own.value.as_deref())).collect()
    }

    #[test]
    fn what_a_film_says_cannot_disguise_itself() {
        let own = Facts::new(
            Path::new("/films/a.mkv"),
            Ok("Type\tMP4\nHead\nTitle\ta\u{202e}b\u{1b}[2J"),
        );
        assert_eq!(
            rows(&own),
            [
                ("File", None),
                ("Name", Some("a.mkv")),
                ("Folder", Some("/films")),
                ("Type", Some("MP4")),
                ("Head", None),
                ("Title", Some("a\\u{202e}b\\u{1b}[2J")),
            ]
        );
        let own = Facts::new(Path::new("a.mkv"), Err(Why::NotStarted));
        assert_eq!(rows(&own).last().unwrap().0, "No more is known");
    }

    #[test]
    fn a_long_value_has_several_rows_and_is_copied_whole() {
        let long = "some words ".repeat(20) + &"x".repeat(200);
        let own = Facts::new(Path::new("a"), Ok(&format!("Comment\t{long}\nNext\tone")));
        let all = rows(&own);
        assert!(all.iter().all(|own| own.1.is_none_or(|own| own.chars().count() <= LINE)));
        assert!(all.len() > 7 && all[3].0.is_empty(), "{all:?}");
        // Any row of it stands for the whole.
        for row in 2..all.len() - 1 {
            assert_eq!(own.text(|own| own == row), long);
        }
        assert_eq!(own.text(|own| own == all.len() - 1), "one");
    }

    #[test]
    fn a_heading_stands_for_what_is_under_it_and_several_rows_have_their_names() {
        let own = Facts::new(Path::new("a"), Ok("Size\t9\nSound\nFormat\tOpus\nRate\t48,000 Hz"));
        assert_eq!(own.text(|own| own == 0), "File\nName: a\nSize: 9\n");
        assert_eq!(own.text(|own| own == 3), "Sound\nFormat: Opus\nRate: 48,000 Hz\n");
        assert_eq!(own.text(|own| own == 2 || own == 5), "Size: 9\nRate: 48,000 Hz\n");
        let all = "File\nName: a\nSize: 9\n\nSound\nFormat: Opus\nRate: 48,000 Hz\n";
        assert_eq!(own.text(|_| true), all);
        assert_eq!(own.text(|_| false), "");
    }
}
