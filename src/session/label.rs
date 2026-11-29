//! dBASE III label definitions and mailing-label output.

use std::fs::File;
use std::path::PathBuf;

use heritage_dos_console::{CodePage, KeyCode, KeyEvent, encode_char};

use crate::dbf::dbase3::{MAX_FILE_BYTES, writer};
use crate::read_input;
use crate::runtime::dbase3::Position;

use super::command::LabelForm;
use super::expression::{Expression, decode_field};
use super::files::{self, StagedFile};
use super::fullscreen::{self, FullScreen, LabelEditor};
use super::report::Output;
use super::write::{ensure_new, io_error, lock_file, lock_snapshot, output_path};
use super::{Session, file_name};

pub(super) const MAX_LINES: usize = 16;
pub(super) const TEXT_WIDTH: usize = 60;
const DIMENSIONS_OFFSET: usize = 1 + TEXT_WIDTH;
const LINES_OFFSET: usize = DIMENSIONS_OFFSET + 12;
const DEFINITION_BYTES: usize = LINES_OFFSET + MAX_LINES * TEXT_WIDTH + 1;
const SIGNATURE: u8 = 0x02;

pub(super) struct Definition {
    // The editor lists width first, while the disk format stores height first.
    pub dimensions: [u16; 6],
    pub remarks: String,
    pub lines: [String; MAX_LINES],
}

impl Default for Definition {
    fn default() -> Self {
        Self {
            dimensions: [35, 5, 0, 1, 0, 1],
            remarks: String::new(),
            lines: Default::default(),
        }
    }
}

impl Definition {
    fn read(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() != DEFINITION_BYTES
            || bytes.first() != Some(&SIGNATURE)
            || bytes.last() != Some(&SIGNATURE)
        {
            return Err("Invalid dBASE label definition");
        }
        let mut dimensions = std::array::from_fn(|index| {
            let offset = DIMENSIONS_OFFSET + index * 2;
            u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
        });
        dimensions.swap(0, 1);
        let definition = Self {
            dimensions,
            remarks: text(&bytes[1..DIMENSIONS_OFFSET]),
            lines: std::array::from_fn(|index| {
                let offset = LINES_OFFSET + index * TEXT_WIDTH;
                text(&bytes[offset..offset + TEXT_WIDTH])
            }),
        };
        definition.layout()?;
        Ok(definition)
    }

    fn bytes(&self) -> Result<Vec<u8>, &'static str> {
        let layout = self.layout()?;
        for source in &self.lines[..layout.height] {
            if !source.trim().is_empty() {
                Expression::validate_syntax(source)?;
            }
        }
        let mut bytes = vec![b' '; DEFINITION_BYTES];
        bytes[0] = SIGNATURE;
        bytes[DEFINITION_BYTES - 1] = SIGNATURE;
        let mut dimensions = self.dimensions;
        dimensions.swap(0, 1);
        for (index, value) in dimensions.into_iter().enumerate() {
            let offset = DIMENSIONS_OFFSET + index * 2;
            bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        write_text(&mut bytes[1..DIMENSIONS_OFFSET], &self.remarks)?;
        for (index, source) in self.lines.iter().enumerate() {
            let offset = LINES_OFFSET + index * TEXT_WIDTH;
            write_text(&mut bytes[offset..offset + TEXT_WIDTH], source)?;
        }
        Ok(bytes)
    }

    fn layout(&self) -> Result<Layout, &'static str> {
        let [width, height, margin, line_gap, space_gap, across] = self.dimensions;
        if width == 0 || across == 0 || !(1..=MAX_LINES).contains(&usize::from(height)) {
            return Err("Enter a height from 1 to 16 and a positive width and labels across");
        }
        let print_width = u64::from(margin)
            + u64::from(across) * u64::from(width)
            + u64::from(across - 1) * u64::from(space_gap);
        if print_width > u64::from(u16::MAX) {
            return Err("Label layout exceeds 65535 columns");
        }
        Ok(Layout {
            width: usize::from(width),
            height: usize::from(height),
            margin: usize::from(margin),
            line_gap: usize::from(line_gap),
            space_gap: usize::from(space_gap),
            across: usize::from(across),
        })
    }
}

fn text(bytes: &[u8]) -> String {
    decode_field(bytes).trim_end_matches(' ').to_owned()
}

fn write_text(destination: &mut [u8], text: &str) -> Result<(), &'static str> {
    let bytes = writer::encode(text)?;
    if bytes.len() > destination.len() {
        return Err("Label remarks and expressions must fit 60 characters");
    }
    destination[..bytes.len()].copy_from_slice(&bytes);
    Ok(())
}

#[derive(Clone, Copy)]
struct Layout {
    width: usize,
    height: usize,
    margin: usize,
    line_gap: usize,
    space_gap: usize,
    across: usize,
}

struct Band {
    layout: Layout,
    rows: Vec<Vec<u8>>,
    used: usize,
}

impl Band {
    fn new(layout: Layout) -> Self {
        Self {
            layout,
            rows: vec![vec![b' '; layout.margin]; layout.height],
            used: 0,
        }
    }

    fn add(&mut self, mut lines: impl Iterator<Item = Vec<u8>>) {
        for row in &mut self.rows {
            let gap = if self.used == 0 {
                0
            } else {
                self.layout.space_gap
            };
            row.resize(row.len() + gap, b' ');
            let end = row.len() + self.layout.width;
            if let Some(line) = lines.next() {
                row.extend(line.into_iter().take(self.layout.width));
            }
            row.resize(end, b' ');
        }
        self.used += 1;
    }

    fn flush(&mut self, output: &mut Vec<u8>) -> Result<(), &'static str> {
        if self.used == 0 {
            return Ok(());
        }
        if !output.is_empty() {
            append_gap(output, self.layout.line_gap)?;
        }
        for row in &mut self.rows {
            let length = row
                .iter()
                .rposition(|&byte| byte != b' ')
                .map_or(0, |end| end + 1);
            append(output, &row[..length])?;
            append(output, b"\r\n")?;
            row.truncate(self.layout.margin);
        }
        self.used = 0;
        Ok(())
    }
}

fn append(output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), &'static str> {
    if output.len() + bytes.len() > MAX_FILE_BYTES {
        return Err("Label output exceeds 64 MiB");
    }
    output.extend_from_slice(bytes);
    Ok(())
}

fn append_gap(output: &mut Vec<u8>, blank_lines: usize) -> Result<(), &'static str> {
    for _ in 0..blank_lines {
        append(output, b"\r\n")?;
    }
    Ok(())
}

fn label_text(value: &str, width: usize) -> Vec<u8> {
    value
        .chars()
        .take(width)
        .map(|ch| {
            if ch.is_control() {
                b' '
            } else {
                encode_char(CodePage::Cp437, ch)
                    .filter(|&byte| byte >= b' ')
                    .unwrap_or(b'?')
            }
        })
        .collect()
}

struct Run {
    bytes: Vec<u8>,
    output: Option<PathBuf>,
    end: Position,
}

pub(super) struct Sample {
    pub preview: Output,
    band: Vec<u8>,
    exported: Vec<u8>,
    line_gap: usize,
    run: Run,
}

impl Sample {
    fn add(&mut self) -> Result<(), &'static str> {
        if self.run.output.is_some() {
            if !self.exported.is_empty() {
                append_gap(&mut self.exported, self.line_gap)?;
            }
            append(&mut self.exported, &self.band)?;
        }
        Ok(())
    }
}

impl Session {
    pub(super) fn edit_label(&mut self, name: &str, create: bool) -> Result<(), String> {
        let target = files::named_path(&self.directory, name, "lbl").map_err(io_error)?;
        let (path, exists) = output_path(&target, "lbl").map_err(io_error)?;
        if create && exists && self.safety {
            return Err("File already exists".into());
        }
        let original = (exists || !create)
            .then(|| read_input(&path, DEFINITION_BYTES))
            .transpose()
            .map_err(io_error)?;
        let definition = if create {
            Definition::default()
        } else {
            Definition::read(original.as_deref().expect("label definition was opened"))?
        };
        self.fullscreen = Some(FullScreen::new(fullscreen::Editor::Label(Box::new(
            LabelEditor::new(path, original, definition, create),
        ))));
        Ok(())
    }

    pub(super) fn save_label(&self, editor: &LabelEditor) -> Result<(), String> {
        let bytes = editor.definition()?.bytes()?;
        let staged = StagedFile::new(&editor.path, &bytes).map_err(io_error)?;
        if let Some(original) = &editor.original {
            let _lock =
                lock_snapshot(&editor.path, original, DEFINITION_BYTES).map_err(io_error)?;
            staged.replace().map_err(io_error)
        } else {
            ensure_new(&editor.path).map_err(io_error)?;
            staged.create().map_err(io_error)
        }
    }

    pub(super) fn run_label(&mut self, form: LabelForm<'_>) -> Result<(), String> {
        let path = files::named_path(&self.directory, form.name, "lbl")
            .and_then(|path| files::resolve(&path))
            .map_err(io_error)?;
        let definition = Definition::read(&read_input(&path, DEFINITION_BYTES).map_err(io_error)?)?;
        let layout = definition.layout()?;
        let fields = self.area()?.table().fields();
        let lines = definition.lines[..layout.height]
            .iter()
            .map(|source| {
                (!source.trim().is_empty())
                    .then(|| Expression::parse(source, fields))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut band = Band::new(layout);
        let mut bytes = Vec::new();
        let end = self.work().scan(&form.scan, |_, context| {
            let mut cells = Vec::with_capacity(layout.height);
            for line in &lines {
                if let Some(expression) = line {
                    let value = expression.evaluate(context)?.to_string();
                    if !value.trim_matches(' ').is_empty() {
                        cells.push(label_text(&value, layout.width));
                    }
                } else {
                    cells.push(Vec::new());
                }
            }
            band.add(cells.into_iter());
            if band.used == layout.across {
                band.flush(&mut bytes)?;
            }
            Ok(())
        })?;
        band.flush(&mut bytes)?;
        let output = form
            .output
            .map(|name| files::named_path(&self.directory, name, "txt"))
            .transpose()
            .map_err(io_error)?;
        let run = Run { bytes, output, end };
        if !form.sample {
            return self.finish_labels(run);
        }
        for _ in 0..layout.across {
            band.add(std::iter::repeat_with(|| vec![b'*'; layout.width]));
        }
        let mut bytes = Vec::new();
        band.flush(&mut bytes)?;
        let mut preview = Output::new(bytes.clone());
        preview.set_footer("More sample labels?  Y Repeat  N Continue  Esc Cancel");
        let mut sample = Sample {
            preview,
            band: bytes,
            exported: Vec::new(),
            line_gap: layout.line_gap,
            run,
        };
        sample.add()?;
        self.label_sample = Some(sample);
        Ok(())
    }

    pub(super) fn label_sample_key(
        &mut self,
        mut sample: Sample,
        key: KeyEvent,
    ) -> Result<(), String> {
        if !key.modifiers.ctrl && !key.modifiers.alt {
            match key.code {
                KeyCode::Esc => return Ok(()),
                KeyCode::Char('y' | 'Y') => sample.add()?,
                KeyCode::Char('n' | 'N') => {
                    if sample.run.output.is_some() {
                        if !sample.run.bytes.is_empty() {
                            append_gap(&mut sample.exported, sample.line_gap)?;
                            append(&mut sample.exported, &sample.run.bytes)?;
                        }
                        sample.run.bytes = sample.exported;
                    }
                    return self.finish_labels(sample.run);
                }
                _ => {}
            }
        }
        self.label_sample = Some(sample);
        Ok(())
    }

    fn finish_labels(&mut self, run: Run) -> Result<(), String> {
        if let Some(target) = run.output {
            let (path, exists) = output_path(&target, "txt").map_err(io_error)?;
            if exists && self.safety {
                return Err("File already exists".into());
            }
            let staged = StagedFile::new(&path, &run.bytes).map_err(io_error)?;
            if exists {
                let _lock = lock_file(&path, File::try_lock).map_err(io_error)?;
                staged.replace().map_err(io_error)?;
            } else {
                ensure_new(&path).map_err(io_error)?;
                staged.create().map_err(io_error)?;
            }
            self.screen
                .line(&format!("Labels written to {}", file_name(&path)));
        } else {
            self.print_output = Some(Output::new(run.bytes));
        }
        self.area_mut()?.set_position(run.end);
        self.sync_relation()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_the_published_binary_layout() {
        let mut bytes = vec![b' '; 1034];
        bytes[0] = 2;
        bytes[1033] = 2;
        bytes[1..5].copy_from_slice(b"Caf\x82");
        bytes[61..73].copy_from_slice(&[2, 0, 44, 1, 3, 0, 4, 0, 5, 0, 6, 0]);
        bytes[73..77].copy_from_slice(b"NAME");
        bytes[133..139].copy_from_slice(b"'Caf\x82'");
        bytes[973..976].copy_from_slice(b"ZIP");

        let definition = Definition::read(&bytes).unwrap();
        assert_eq!(definition.dimensions, [300, 2, 3, 4, 5, 6]);
        assert_eq!(definition.remarks, "Café");
        assert_eq!(&definition.lines[..3], ["NAME", "'Café'", ""]);
        assert_eq!(definition.lines[15], "ZIP");
        assert_eq!(definition.bytes().unwrap(), bytes);
    }

    #[test]
    fn rejects_invalid_signatures_dimensions_and_expressions() {
        let bytes = Definition::default().bytes().unwrap();
        assert!(Definition::read(&bytes[..1033]).is_err());
        for (offset, value) in [(0, 0), (1033, 0), (61, 17), (63, 0), (71, 0), (72, 255)] {
            let mut corrupted = bytes.clone();
            corrupted[offset] = value;
            assert!(Definition::read(&corrupted).is_err(), "offset {offset}");
        }
        let mut definition = Definition::default();
        definition.lines[0] = "TRIM(".to_owned();
        assert_eq!(definition.bytes(), Err("Syntax error"));
        definition.lines[0] = "'😀'".to_owned();
        assert!(definition.bytes().is_err());
    }
}
