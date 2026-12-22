use image::{RgbaImage, imageops};
use std::{collections::HashSet, fs, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command};
use windows::{
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::{Editing::{MediaClip, MediaComposition, VideoFramePrecision}, Ocr::OcrEngine},
    Storage::{StorageFile, Streams::{DataReader, DataWriter}},
    Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn ocr(image: &RgbaImage) -> Result<String> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()?; }
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let max = OcrEngine::MaxImageDimension()?;
    let (w, h) = image.dimensions();
    let long = w.max(h);
    let resized = (long > max).then(|| imageops::resize(
        image, ((w as u64 * max as u64 / long as u64) as u32).max(1),
        ((h as u64 * max as u64 / long as u64) as u32).max(1), imageops::FilterType::Triangle,
    ));
    let image = resized.as_ref().unwrap_or(image);
    let bitmap = SoftwareBitmap::CreateWithAlpha(BitmapPixelFormat::Rgba8, image.width() as i32,
        image.height() as i32, BitmapAlphaMode::Ignore)?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(image.as_raw())?;
    bitmap.CopyFromBuffer(&writer.DetachBuffer()?)?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let lines = result.Lines()?.into_iter().filter_map(|line| line.Text().ok().map(|s| s.to_string()));
    Ok(lines.collect::<Vec<_>>().join("\n"))
}

fn videos(folder: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(folder).into_iter().flatten().filter_map(|entry| {
        let path = entry.ok()?.path();
        path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")).then_some(path)
    })
}

pub fn record() -> Result<Option<PathBuf>> {
    let topbar = PathBuf::from(std::env::var_os("ProgramFiles").ok_or("Không tìm thấy Program Files.")?)
        .join("topbar").join("topbar.exe");
    if !topbar.is_file() { return Err("Cần cài WinRust Topbar để quay video.".into()); }
    let folder = PathBuf::from(std::env::var_os("USERPROFILE").ok_or("Không tìm thấy hồ sơ Windows.")?)
        .join("Videos").join("Screen Recordings");
    let before: HashSet<_> = videos(&folder).collect();
    let status = Command::new(topbar).args(["--clip", "video"]).creation_flags(0x0800_0000).status()?;
    if !status.success() { return Err(format!("Topbar không quay được video ({status}).").into()); }
    Ok(videos(&folder).filter(|path| !before.contains(path))
        .max_by_key(|path| fs::metadata(path).and_then(|m| m.modified()).ok()))
}

pub fn thumbnail(path: &Path) -> Result<RgbaImage> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()?; }
    let path = windows::core::HSTRING::from(path.to_string_lossy().as_ref());
    let file = StorageFile::GetFileFromPathAsync(&path)?.join()?;
    let clip = MediaClip::CreateFromFileAsync(&file)?.join()?;
    let composition = MediaComposition::new()?;
    composition.Clips()?.Append(&clip)?;
    let frame = composition.GetThumbnailAsync(windows::Foundation::TimeSpan { Duration: 0 },
        960, 540, VideoFramePrecision::NearestFrame)?.join()?;
    let stream = frame.GetInputStreamAt(0)?;
    let reader = DataReader::CreateDataReader(&stream)?;
    let length = u32::try_from(frame.Size()?)?;
    let count = reader.LoadAsync(length)?.join()?;
    let mut bytes = vec![0; count as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(image::load_from_memory(&bytes)?.into_rgba8())
}

pub fn play(path: &Path) -> std::io::Result<()> {
    Command::new("explorer.exe").arg(path).spawn().map(|_| ())
}
