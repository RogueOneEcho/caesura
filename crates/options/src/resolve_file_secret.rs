//! Resolve secret option values from files.

use crate::OptionIssue;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

/// Replace `path` with the contents of its file, stored in `value`.
///
/// - Leaves `value` unchanged if `path` is `None`
/// - Trims trailing whitespace from the file contents
/// - Clears `path` after a successful read, so calling again does nothing
/// - `~` is not expanded in `path`
///
/// # Errors
/// - [`OptionIssueKind::Conflict`](crate::OptionIssueKind::Conflict) if both `value` and `path` are set
/// - [`OptionIssueKind::FileNotFound`](crate::OptionIssueKind::FileNotFound) if `path` does not exist
/// - [`OptionIssueKind::FileInvalid`](crate::OptionIssueKind::FileInvalid) if `path` can't be read or is empty
pub fn resolve_file_secret(
    id: &str,
    value: &mut Option<String>,
    path: &mut Option<PathBuf>,
) -> Result<(), OptionIssue> {
    let Some(file) = path.as_deref() else {
        return Ok(());
    };
    let file_id = get_file_option_id(id);
    if value.is_some() {
        return Err(OptionIssue::conflict(id, &file_id));
    }
    let contents = fs::read_to_string(file).map_err(|error| match error.kind() {
        ErrorKind::NotFound => OptionIssue::file_not_found(&file_id, file),
        _ => OptionIssue::file_invalid(&file_id, file, &error.to_string()),
    })?;
    let secret = contents.trim_end();
    if secret.is_empty() {
        return Err(OptionIssue::file_invalid(&file_id, file, "file is empty"));
    }
    *value = Some(secret.to_owned());
    *path = None;
    Ok(())
}

/// Name of the `<id>_file` option that holds the path to a secret file.
pub(crate) fn get_file_option_id(id: &str) -> String {
    format!("{id}_file")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_file_secret_value_only() {
        // Arrange
        let mut value = Some("key".to_owned());

        // Act
        let output = resolve_file_secret("api_key", &mut value, &mut None);

        // Assert
        assert_eq!(output, Ok(()));
        assert_eq!(value, Some("key".to_owned()));
    }

    /// The path is never read when `value` is set, so it doesn't need to exist.
    #[test]
    fn resolve_file_secret_both_set() {
        // Arrange
        let mut value = Some("key".to_owned());
        let mut path = Some(PathBuf::from("/no/such/file"));

        // Act
        let output = resolve_file_secret("api_key", &mut value, &mut path);

        // Assert
        assert_eq!(
            output,
            Err(OptionIssue::conflict("api_key", "api_key_file"))
        );
        assert_eq!(value, Some("key".to_owned()));
    }
}
