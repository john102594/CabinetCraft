//! Minimal CSV reader matching the format used by PackingSolver.

use std::fs;
use std::path::Path;

use crate::error::{Error, Result};

/// A CSV file split into a header and rows.
pub(crate) struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub source: String,
}

impl Table {
    pub fn read(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
        Ok(Self::parse(&content, &path.display().to_string()))
    }

    pub fn parse(content: &str, source: &str) -> Self {
        let mut lines = content.lines().filter(|line| !line.trim().is_empty());
        let header = lines.next().map(split_line).unwrap_or_default();
        let rows = lines.map(split_line).collect();
        Table {
            header,
            rows,
            source: source.to_string(),
        }
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.header.iter().position(|column| column == name)
    }

    pub fn require(&self, name: &'static str) -> Result<usize> {
        self.index_of(name).ok_or(Error::MissingColumn {
            table: self.source.clone(),
            column: name,
        })
    }

    /// Value of a cell, or the empty string when the column or the cell is
    /// missing (the C++ readers behave the same way).
    pub fn value<'a>(&'a self, row: &'a [String], index: Option<usize>) -> &'a str {
        index
            .and_then(|index| row.get(index))
            .map(|value| value.as_str())
            .unwrap_or("")
    }
}

fn split_line(line: &str) -> Vec<String> {
    line.split(',')
        .map(|cell| cell.trim().to_string())
        .collect()
}

pub(crate) fn parse_length(value: &str, table: &str, column: &str) -> Result<i64> {
    if let Ok(value) = value.parse::<i64>() {
        return Ok(value);
    }
    // Upstream uses `std::stol`, which parses the leading integer and
    // ignores a trailing decimal part (e.g. "2150.0").
    if let Ok(value) = value.parse::<f64>() {
        return Ok(value as i64);
    }
    Err(Error::Parse {
        table: table.to_string(),
        column: column.to_string(),
        value: value.to_string(),
    })
}

pub(crate) fn parse_profit(value: &str, table: &str, column: &str) -> Result<f64> {
    value.parse::<f64>().map_err(|_| Error::Parse {
        table: table.to_string(),
        column: column.to_string(),
        value: value.to_string(),
    })
}

/// Boolean encoded as `std::stol(...) != 0`, with a `true`/`false` fallback.
pub(crate) fn parse_bool(value: &str, table: &str, column: &str) -> Result<bool> {
    match value {
        "true" | "True" => Ok(true),
        "false" | "False" => Ok(false),
        _ => parse_length(value, table, column).map(|number| number != 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_crlf_and_trims_cells() {
        let table = Table::parse("ID, WIDTH\r\n0, 10\r\n1, 20\r\n", "test");
        assert_eq!(table.header, vec!["ID", "WIDTH"]);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.index_of("WIDTH"), Some(1));
        assert_eq!(table.value(&table.rows[1], Some(1)), "20");
        assert_eq!(table.value(&table.rows[1], Some(9)), "");
    }
}
