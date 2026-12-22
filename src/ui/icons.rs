//! The coloured icons in the menu, and the one of the program.

use windows::core::{Error, Interface, Result, PCWSTR};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::LibraryLoader::{FindResourceW, LoadResource, LockResource, SizeofResource};
use windows::Win32::UI::WindowsAndMessaging::{LookupIconIdFromDirectoryEx, LR_DEFAULTCOLOR, RT_GROUP_ICON, RT_ICON};

use crate::winui::Microsoft::UI::Xaml::Controls::ImageIcon;
use crate::winui::Microsoft::UI::Xaml::Media::Imaging::{BitmapImage, SvgImageSource};
use crate::winui::Windows::Storage::Streams::IRandomAccessStream;

const ICONS: [(&str, &[u8]); 7] = [
    ("IconGeneral", include_bytes!("../../assets/icons/general.svg")),
    ("IconAudio", include_bytes!("../../assets/icons/audio.svg")),
    ("IconDisplay", include_bytes!("../../assets/icons/display.svg")),
    ("IconActions", include_bytes!("../../assets/icons/actions.svg")),
    ("IconHotkeys", include_bytes!("../../assets/icons/hotkeys.svg")),
    ("IconHomeAssistant", include_bytes!("../../assets/icons/home_assistant.svg")),
    ("IconAbout", include_bytes!("../../assets/icons/about.svg")),
];

fn stream(content: &[u8]) -> Result<IRandomAccessStream> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(content)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    stream.cast()
}

fn resource(kind: PCWSTR, number: u16) -> Result<&'static [u8]> {
    unsafe {
        let found = FindResourceW(None, PCWSTR(std::ptr::without_provenance(number.into())), kind);
        if found.is_invalid() {
            return Err(Error::from_thread());
        }
        let content = LockResource(LoadResource(None, found)?);
        Ok(std::slice::from_raw_parts(content.cast(), SizeofResource(None, found) as usize))
    }
}

/// The build puts app.ico into the program file; its pictures are PNG files.
fn app_icon() -> Result<&'static [u8]> {
    let sizes = resource(RT_GROUP_ICON, 1)?;
    let largest = unsafe { LookupIconIdFromDirectoryEx(sizes.as_ptr(), true, 256, 256, LR_DEFAULTCOLOR) };
    resource(RT_ICON, largest as u16)
}

pub fn show() -> Result<()> {
    for (name, svg) in ICONS {
        let image = SvgImageSource::new()?;
        // Drawn as soon as it is loaded.
        drop(image.SetSourceAsync(&stream(svg)?)?);
        super::find::<ImageIcon>(name)?.SetSource(&image)?;
    }
    let image = BitmapImage::new()?;
    drop(image.SetSourceAsync(&stream(app_icon()?)?)?);
    super::find::<ImageIcon>("AppIcon")?.SetSource(&image)
}
