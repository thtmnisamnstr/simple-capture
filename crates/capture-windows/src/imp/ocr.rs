//! Reads the text in a frame with the text recognition Windows has for its installed languages.

use std::sync::Arc;

use sc_core::project::RectNorm;
use sc_core::sensitive::{TextLine, TextWord};
use sc_platform::{Error, FrameBuffer, Result, TextReader};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

struct WinReader(OcrEngine);

/// `None` when none of the person's languages has text recognition installed.
pub fn text_reader() -> Option<Arc<dyn TextReader>> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().ok()?;
    Some(Arc::new(WinReader(engine)))
}

impl TextReader for WinReader {
    fn read(&self, frame: &FrameBuffer) -> Result<Vec<TextLine>> {
        let mut grey = Vec::new();
        let size = frame.0.size();
        frame.0.with_nv12(&mut |v| {
            for row in v.y.chunks(v.y_stride).take(v.size.h as usize) {
                grey.extend_from_slice(&row[..v.size.w as usize]);
            }
        })?;
        self.lines(&grey, size.w, size.h)
            .map_err(|e| Error::Other(format!("read text: {e}")))
    }
}

impl WinReader {
    fn lines(&self, grey: &[u8], w: u32, h: u32) -> windows::core::Result<Vec<TextLine>> {
        let bytes = DataWriter::new()?;
        bytes.WriteBytes(grey)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &bytes.DetachBuffer()?,
            BitmapPixelFormat::Gray8,
            w as i32,
            h as i32,
        )?;
        let found = self.0.RecognizeAsync(&bitmap)?.join()?;
        let (w, h) = (f64::from(w), f64::from(h));
        let mut out = Vec::new();
        for line in found.Lines()? {
            let mut words = Vec::new();
            for word in line.Words()? {
                let r = word.BoundingRect()?;
                words.push(TextWord {
                    text: word.Text()?.to_string_lossy(),
                    rect: RectNorm {
                        x: f64::from(r.X) / w,
                        y: f64::from(r.Y) / h,
                        w: f64::from(r.Width) / w,
                        h: f64::from(r.Height) / h,
                    },
                });
            }
            out.push(words);
        }
        Ok(out)
    }
}
