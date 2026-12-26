//! Interactive TUI File & Directory Browser modal (`FileBrowserState`).
//!
//! Used by Settings, Downloads, and Offline pages to pick folders (`download_dir`,
//! `offline_dir`), binaries (`external_player`, `yt-dlp`, `ffmpeg`), `cookies.txt`,
//! and Backup / Takeout / FreeTube import & export files directly inside the Terminal
//! on both Windows (drive-letter selector `C:\`..`Z:\`) and Linux (`/` & `~`).
use super::{HitAction, HitMap, centered_rect, render_scrim};
use crate::core::i18n::t;
use crate::tui::theme::{Theme, fit_text};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use std::path::{Path, PathBuf};
use unicode_width::UnicodeWidthStr;

/// Selection mode of the TUI file browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePickerMode {
    /// Pick an existing directory (or create one).
    PickDirectory,
    /// Pick an existing file matching optional extension filters.
    PickFile,
    /// Choose a directory + filename for exporting/saving a file.
    SaveFile,
}

/// Identifies what setting or operation receives the chosen path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileBrowserPurpose {
    DownloadDir,
    OfflineDir,
    ExternalPlayer,
    YtDlpPath,
    FfmpegPath,
    ImportCookiesTxt,
    ImportBackupOrData,
    ImportFreeTubeBlocked,
    ExportBackupJson,
    ExportSubsCsv,
    ExportSubsOpml,
}

/// Interactive action emitted by [`render_file_browser`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileBrowserAction {
    UpDir,
    SelectEntry(usize),
    Confirm,
    Cancel,
    ToggleNameInput,
    CreateDir,
    SwitchRoot(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
}

/// Complete state of the TUI file & directory browser modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileBrowserState {
    pub title: String,
    pub mode: FilePickerMode,
    pub purpose: FileBrowserPurpose,
    pub cwd: PathBuf,
    pub entries: Vec<FsEntry>,
    pub selected: usize,
    pub scroll: usize,
    pub extensions: Vec<String>,
    /// Used for `SaveFile` filename or creating a new subfolder (`MkDir`).
    pub name_input: String,
    pub editing_name: bool,
    pub error: Option<String>,
}

impl FileBrowserState {
    pub fn open(
        title: impl Into<String>,
        mode: FilePickerMode,
        purpose: FileBrowserPurpose,
        start_dir: PathBuf,
        extensions: Vec<String>,
        default_filename: Option<String>,
    ) -> Self {
        let cwd = if start_dir.is_dir() {
            start_dir
        } else if let Some(parent) = start_dir.parent().filter(|p| p.is_dir()) {
            parent.to_path_buf()
        } else {
            default_start_dir()
        };
        let mut st = Self {
            title: title.into(),
            mode,
            purpose,
            cwd,
            entries: Vec::new(),
            selected: 0,
            scroll: 0,
            extensions: extensions
                .into_iter()
                .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
                .collect(),
            name_input: default_filename.unwrap_or_default(),
            editing_name: false,
            error: None,
        };
        st.reload();
        st
    }

    /// Reads `self.cwd` from disk, sorting directories first then matching files alphabetically.
    pub fn reload(&mut self) {
        self.entries.clear();
        self.error = None;
        let read = match std::fs::read_dir(&self.cwd) {
            Ok(rd) => rd,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for item in read.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            let meta = item.metadata().ok();
            let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
            if is_dir {
                dirs.push(FsEntry {
                    name,
                    path,
                    is_dir: true,
                    size_bytes: 0,
                });
            } else if self.mode != FilePickerMode::PickDirectory {
                let ext_ok = self.extensions.is_empty()
                    || path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| self.extensions.iter().any(|x| x.eq_ignore_ascii_case(e)));
                if ext_ok {
                    files.push(FsEntry {
                        name,
                        path,
                        is_dir: false,
                        size_bytes: meta.map(|m| m.len()).unwrap_or(0),
                    });
                }
            }
        }
        dirs.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        files.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        self.entries.extend(dirs);
        self.entries.extend(files);
        self.selected = 0;
        self.scroll = 0;
    }

    pub fn navigate_to(&mut self, dir: PathBuf) {
        if dir.is_dir() {
            self.cwd = dir;
            self.reload();
        }
    }

    pub fn go_parent(&mut self) {
        if let Some(parent) = self.cwd.parent() {
            self.cwd = parent.to_path_buf();
            self.reload();
        }
    }

    pub fn move_selection(&mut self, delta: isize, visible_rows: usize) {
        if self.entries.is_empty() {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        let max = self.entries.len().saturating_sub(1) as isize;
        self.selected = (self.selected as isize + delta).clamp(0, max) as usize;
        let vis = visible_rows.max(1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + vis {
            self.scroll = self.selected + 1 - vis;
        }
    }

    /// Creates a new directory inside `self.cwd` from `self.name_input` and enters it.
    pub fn create_subdir(&mut self) -> bool {
        let clean = self.name_input.trim();
        if clean.is_empty() || clean.contains(['/', '\\']) {
            self.error = Some(t("Enter a valid folder name").to_string());
            return false;
        }
        let target = self.cwd.join(clean);
        match std::fs::create_dir_all(&target) {
            Ok(()) => {
                self.name_input.clear();
                self.editing_name = false;
                self.navigate_to(target);
                true
            }
            Err(e) => {
                self.error = Some(e.to_string());
                false
            }
        }
    }

    /// Activates the currently selected entry: enters directories, or returns the selected file path.
    pub fn activate_selected(&mut self) -> Option<PathBuf> {
        let entry = self.entries.get(self.selected).cloned()?;
        if entry.is_dir {
            self.navigate_to(entry.path);
            None
        } else {
            Some(entry.path)
        }
    }

    /// Resolves the final confirmed path according to `self.mode`.
    pub fn confirm_path(&mut self) -> Option<PathBuf> {
        match self.mode {
            FilePickerMode::PickDirectory => Some(self.cwd.clone()),
            FilePickerMode::PickFile => {
                let entry = self.entries.get(self.selected).cloned()?;
                if entry.is_dir {
                    self.navigate_to(entry.path);
                    None
                } else {
                    Some(entry.path)
                }
            }
            FilePickerMode::SaveFile => {
                let name = self.name_input.trim();
                if name.is_empty() {
                    self.error = Some(t("Enter a file name first").to_string());
                    return None;
                }
                Some(self.cwd.join(name))
            }
        }
    }
}

/// Returns available quick-jump roots (Windows existing drive letters `C:\`..`Z:\`, Linux `/` & `~`).
pub fn quick_roots() -> Vec<(String, PathBuf)> {
    let mut roots = Vec::new();
    if let Some(home) = dirs::home_dir() {
        roots.push(("~".into(), home));
    }
    if let Some(dl) = dirs::download_dir() {
        roots.push(("Downloads".into(), dl));
    }
    #[cfg(windows)]
    {
        for letter in b'C'..=b'Z' {
            let p = PathBuf::from(format!("{}:\\", letter as char));
            if p.exists() {
                roots.push((format!("{}:", letter as char), p));
            }
        }
    }
    #[cfg(not(windows))]
    {
        roots.push(("/".into(), PathBuf::from("/")));
    }
    roots
}

fn default_start_dir() -> PathBuf {
    dirs::home_dir()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn format_short_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// Renders the interactive TUI File & Directory Browser modal and returns the visible entry rows.
pub fn render_file_browser(
    frame: &mut Frame<'_>,
    bounds: Rect,
    state: &FileBrowserState,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    render_scrim(frame, bounds, Style::default().bg(theme.scrim));
    hits.push(bounds, HitAction::FileBrowser(FileBrowserAction::Cancel));

    let modal_w = 82u16.min(bounds.width.saturating_sub(2));
    let modal_h = 26u16.min(bounds.height.saturating_sub(2));
    let modal = centered_rect(modal_w, modal_h, bounds);
    frame.render_widget(Clear, modal);

    let block = Block::default()
        .title(format!(" 📁 {} ", state.title))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(modal);
    frame.render_widget(block, modal);
    if inner.width < 20 || inner.height < 8 {
        return 1;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .split(inner);

    // Row 0: Quick root jumps (~, Downloads, C:, D:, F:, /...)
    let mut rx = chunks[0].x;
    let up_lbl = " ↑ .. ";
    let up_w = UnicodeWidthStr::width(up_lbl) as u16;
    let up_r = Rect::new(rx, chunks[0].y, up_w, 1);
    frame.render_widget(Paragraph::new(up_lbl).style(theme.chip_style(false)), up_r);
    hits.push(up_r, HitAction::FileBrowser(FileBrowserAction::UpDir));
    rx += up_w + 1;

    for (label, path) in quick_roots() {
        let chip = format!(" {label} ");
        let w = UnicodeWidthStr::width(chip.as_str()) as u16;
        if rx + w > chunks[0].x + chunks[0].width {
            break;
        }
        let active = Path::new(&state.cwd) == path.as_path();
        let r = Rect::new(rx, chunks[0].y, w, 1);
        frame.render_widget(Paragraph::new(chip).style(theme.chip_style(active)), r);
        hits.push(r, HitAction::FileBrowser(FileBrowserAction::SwitchRoot(path)));
        rx += w + 1;
    }

    // Row 1: Current path display
    let cwd_str = state.cwd.to_string_lossy();
    frame.render_widget(
        Paragraph::new(format!(" {}", fit_text(&cwd_str, chunks[1].width.saturating_sub(2) as usize)))
            .style(Style::default().fg(theme.link).bg(theme.bg)),
        chunks[1],
    );

    // Row 2: Directory entries list
    let list = chunks[2];
    let vis = list.height as usize;
    if let Some(err) = &state.error {
        frame.render_widget(
            Paragraph::new(fit_text(&format!("⚠ {err}"), list.width as usize))
                .style(Style::default().fg(theme.error)),
            list,
        );
    } else if state.entries.is_empty() {
        frame.render_widget(
            Paragraph::new(format!("  {}", t("Empty folder"))).style(theme.muted()),
            list,
        );
    } else {
        for (idx, entry) in state
            .entries
            .iter()
            .enumerate()
            .skip(state.scroll)
            .take(vis)
        {
            let y = list.y + (idx - state.scroll) as u16;
            let is_sel = idx == state.selected;
            let style = if is_sel {
                theme.accent_pill()
            } else if entry.is_dir {
                Style::default()
                    .fg(theme.link)
                    .bg(theme.surface)
                    .add_modifier(Modifier::BOLD)
            } else {
                theme.surface_style()
            };
            let icon = if entry.is_dir { "📁" } else { "📄" };
            let right_meta = if entry.is_dir {
                String::new()
            } else {
                format_short_size(entry.size_bytes)
            };
            let right_w = UnicodeWidthStr::width(right_meta.as_str()) as u16;
            let name_w = list.width.saturating_sub(right_w + 5) as usize;
            let label = format!(" {icon} {}", fit_text(&entry.name, name_w));
            let lw = UnicodeWidthStr::width(label.as_str()) as u16;
            let pad = list.width.saturating_sub(lw + right_w) as usize;
            let row = Rect::new(list.x, y, list.width, 1);
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(label, style),
                    Span::styled(" ".repeat(pad), style),
                    Span::styled(right_meta, style),
                ])),
                row,
            );
            hits.push(row, HitAction::FileBrowser(FileBrowserAction::SelectEntry(idx)));
        }
    }

    // Row 3: Filename / New Folder input bar
    let input_area = chunks[3];
    let label = match state.mode {
        FilePickerMode::SaveFile => format!(" {}: ", t("File name")),
        _ => format!(" {}: ", t("New folder")),
    };
    let cursor = if state.editing_name { "▏" } else { "" };
    let input_line = format!("{label}{}{cursor}", state.name_input);
    let ir = Rect::new(input_area.x, input_area.y, input_area.width, 1);
    frame.render_widget(
        Paragraph::new(fit_text(&input_line, input_area.width as usize)).style(
            if state.editing_name {
                Style::default().fg(theme.text).bg(theme.bg).add_modifier(Modifier::BOLD)
            } else {
                theme.muted()
            },
        ),
        ir,
    );
    hits.push(ir, HitAction::FileBrowser(FileBrowserAction::ToggleNameInput));

    // Row 4: Action buttons ([Confirm] [New Folder] [Cancel])
    let foot = chunks[4];
    let confirm_lbl = match state.mode {
        FilePickerMode::PickDirectory => format!(" ✓ {} ", t("Use this folder")),
        FilePickerMode::PickFile => format!(" ✓ {} ", t("Open selected file")),
        FilePickerMode::SaveFile => format!(" ✓ {} ", t("Save here")),
    };
    let mut fx = foot.x;
    for (lbl, style, act) in [
        (confirm_lbl, theme.accent_pill(), FileBrowserAction::Confirm),
        (
            format!(" + {} [n] ", t("New folder")),
            theme.chip_style(false),
            FileBrowserAction::CreateDir,
        ),
        (
            format!(" × {} [Esc] ", t("Cancel")),
            theme.chip_style(false),
            FileBrowserAction::Cancel,
        ),
    ] {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if fx + w > foot.x + foot.width {
            break;
        }
        let r = Rect::new(fx, foot.y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(style), r);
        hits.push(r, HitAction::FileBrowser(act));
        fx += w + 1;
    }

    vis.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browses_filters_extensions_and_creates_subdirectories() {
        let root = std::env::temp_dir().join(format!("stube-fb-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("alpha_dir")).unwrap();
        std::fs::write(root.join("backup.json"), b"{}").unwrap();
        std::fs::write(root.join("ignore.txt"), b"hi").unwrap();

        let mut fb = FileBrowserState::open(
            "Pick JSON",
            FilePickerMode::PickFile,
            FileBrowserPurpose::ImportBackupOrData,
            root.clone(),
            vec!["json".into()],
            None,
        );
        // Directories first, then matching .json file; .txt filtered out.
        assert_eq!(fb.entries.len(), 2);
        assert!(fb.entries[0].is_dir);
        assert_eq!(fb.entries[0].name, "alpha_dir");
        assert_eq!(fb.entries[1].name, "backup.json");

        fb.name_input = "new_sub".into();
        assert!(fb.create_subdir());
        assert_eq!(fb.cwd, root.join("new_sub"));
        fb.go_parent();
        assert_eq!(fb.cwd, root);

        let _ = std::fs::remove_dir_all(&root);
    }
}

