//! What is known of the film, in a window of its own.

use std::path::Path;

use capstan_keeper::Why;
use paranoid_ui::{
    Id, Offer, Size, Table, TableCell, TableColumn, TableData, Ui, UiError, WindowId,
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

    /// The whole value that a row is a part of.
    fn value(&self, row: usize) -> String {
        let is_first = |own: &Row| own.value.is_none() || !own.name.is_empty();
        let from = (0..=row).rev().find(|own| self.0.get(*own).is_none_or(is_first)).unwrap_or(row);
        let mut own = self.0.iter().skip(from);
        let first = own.next().and_then(|own| own.value.clone()).unwrap_or_default();
        own.take_while(|own| !is_first(own))
            .filter_map(|own| own.value.as_deref())
            .fold(first, |all, own| all + own)
    }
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

/// The rows of the window.
pub(crate) type Sheet<M> = Id<Table<Facts, M>>;

pub(crate) fn build<M: Clone + 'static>(ui: &mut Ui<M>, facts: Facts) -> Result<Sheet<M>, UiError> {
    ui.set_margin(0);
    let columns = vec![TableColumn::new("Name"), TableColumn::new("Value").grows()];
    let table = Table::new(columns, facts).without_headings();
    let table = ui.add_view(ui.root(), table, ROOM)?;
    ui.focus(table)?;
    Ok(table)
}

/// Puts the value of the row that is selected on the clipboard.
pub(crate) fn copy<M: Clone + 'static>(ui: &mut Ui<M>, sheet: Sheet<M>) -> Result<(), UiError> {
    let own = ui.view(sheet)?;
    let value = own.selected().map(|row| own.data().value(row)).filter(|own| !own.is_empty());
    if let Some(value) = value {
        ui.copy(Offer::new().text(value));
    }
    Ok(())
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
        for row in 2..all.len() - 1 {
            assert_eq!(own.value(row), long);
        }
        assert_eq!((own.value(all.len() - 1), own.value(0)), ("one".to_owned(), String::new()));
    }
}
