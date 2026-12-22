# BigPictureTV

BigPictureTV turns your PC into a console when you want to play on the TV.

Open Steam Big Picture and the picture moves to the TV, the sound follows it, HDR comes on and anything that gets in the way is put aside. Close Big Picture and your displays, sound and Windows settings go back to how they were. You never have to open Windows display or sound settings for this again.

It sits in the system tray and needs no attention after the first setup.

## What it does

When the game window opens, BigPictureTV can:

- turn on the displays you chose, turn off the others, and set a resolution and refresh rate for each one
- switch sound to the TV, or to any other playback device
- turn on HDR
- turn off Night Light
- switch to the High performance power plan
- pause music and video that is playing
- close Discord
- press key combinations for other apps
- tell Home Assistant that you started playing, for example so that it turns on the TV

When the game window closes, the displays, sound, HDR, Night Light and the power plan go back to how they were, and Discord opens again if it was closed. Paused players stay paused, and what a key combination did in another app cannot be undone.

The game window is Steam Big Picture by default. Playnite works too, in its fullscreen mode, and so does any other program: pick **Custom** and type a part of its window title.

## Requirements

- Windows 11
- [Windows App Runtime](https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads) 2.x. It is a free component from Microsoft that many apps share. If it is missing, BigPictureTV says so at start and offers to open the download page. Pick the **Installer (x64)** of the latest stable version.

## Installation

1. Download `BigPictureTV.exe` from the [latest release](https://github.com/Slonick/BigPictureTV/releases/latest).
2. Put it in a folder of its own.
3. Run it.

There is no installer. The app is portable: settings, the log and everything else it saves are kept next to `BigPictureTV.exe`. The folder has to be one that you can write to, so not `Program Files`. To move the app, move the whole folder. On another PC, or for another Windows user, enter the MQTT password again: it is encrypted for the user who typed it.

Starting the app opens the settings window. Closing the window leaves the app running in the tray; click the tray icon, or start the app again, to bring the window back. With **Start with Windows** turned on, Windows starts the app with `--tray`, which skips the window.

## Setting it up

Most people only need two pages.

**Display.** Tick the displays that should be on while you play, usually just the TV. If you tick more than one, the one you ticked first becomes the main display. Resolution and refresh rate stay as they are in Windows unless you choose them here. A display that is switched off stays in the list once the app has seen it, so you can set up the TV without turning it on. If the TV needs a while to wake up, the app keeps trying for as long as the game window is open.

**Audio.** Leave "In game mode" on **Automatic** and the sound goes to the TV you ticked. Afterwards, sound and calls each go back to the device they used before. If you play through a receiver or a headset, pick that device instead.

Then press **Try game mode** on the General page to see the result without starting Steam, and **Return to desktop** to go back.

The other pages:

- **General**: which window starts game mode, skipping the Big Picture intro video, staying on the desktop while a Sunshine stream is running, and starting with Windows.
- **Actions**: HDR, Night Light, power plan, media and Discord.
- **Hotkeys**: a shortcut of your own that returns to the desktop from anywhere, for example when the TV shows no picture, and key combinations to press in other apps when game mode starts or ends.
- **Home Assistant**: enter the address of your MQTT broker. A "Big Picture Mode" sensor appears in Home Assistant by itself and is on while you play. It is shown as unavailable while the app is not running.

The connection to the broker is not encrypted at first, because most brokers at home are not set up for it. The user name and password are then readable for anyone on your network. If your broker has a certificate that Windows trusts, turn on **Encrypt the connection**; the question mark next to it opens the instructions for the Mosquitto add-on. For a certificate of your own, import its certificate authority into Windows under **Trusted Root Certification Authorities**.

Home Assistant can also start game mode and return to the desktop: turn on **Allow commands from Home Assistant** under **Advanced**. Without encryption the app asks first, because someone on your network could then do the same.

The interface follows the language of Windows. To use another one, pick it under **Language** on the General page. Available: English, Chinese (Simplified and Traditional), Czech, French, German, Italian, Japanese, Korean, Polish, Portuguese (Brazil), Russian, Spanish, Thai, Turkish and Ukrainian.

## Updates

BigPictureTV checks this repository for a new release once a day and tells you when there is one. Open the settings and press **Install update** on the About page: the app downloads the new version, checks its signature, replaces itself and restarts. If the new version does not start, the current one comes back. An update during a game leaves the displays alone.

To update by hand, exit the app from the tray menu and replace `BigPictureTV.exe` with the new one. The `.sig` file in a release is only for the app itself.

## Removing the app

Turn off **Start with Windows** on the General page, exit the app from the tray menu and delete its folder. The app keeps nothing outside that folder except the start-up entry.

## Privacy

BigPictureTV has no analytics and sends no data about you or your PC to its author. It connects to other systems only in these cases:

- **Updates.** Once a day it asks GitHub for the latest release of this repository. When you press **Install update**, it downloads that release. As with any download, GitHub sees your IP address.
- **Home Assistant.** If you turn it on, the app connects to the MQTT broker that you entered and tells it whether game mode is on.
- **Report a problem.** The button opens a form on GitHub in your browser. Nothing is sent until you submit it.

## Code signing policy

The project is applying for free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org). Until that is granted, releases carry no Windows signature, and Windows or an antivirus may warn about them.

- Author, reviewer and approver: [Slonick](https://github.com/Slonick)
- Only programs that GitHub Actions built from this repository will be signed, and every release will be approved by hand.
- What the app sends to other systems is described under [Privacy](#privacy).

## If something goes wrong

- **The TV shows no picture.** Press the shortcut you set on the Hotkeys page to return to the desktop.
- **Music or a video keeps playing.** The app pauses what Windows knows about, the same as the pause key on a keyboard. In browsers based on Chromium this can be turned off: set `chrome://flags/#hardware-media-key-handling` to Enabled.
- **The displays did not come back.** Start BigPictureTV again. It notices that it was interrupted and finishes restoring the desktop. `Win + P` always works as a last resort.
- **Game mode does not start.** Check which game window is chosen on the General page. With **Custom**, the text has to be a part of the title that the window really shows.
- **Something else.** Press **Report a problem** on the About page. It opens a form on GitHub with the app version, the Windows version and your settings filled in; the address, sign-in and topics of your MQTT broker are left out. Nothing is sent until you submit the form. Please attach `log.txt`, which is next to `BigPictureTV.exe`, and look through it first: issues are public.

## Known issues

- **Steam's window is huge after Big Picture and cannot be made smaller.** This is how Steam behaves, not BigPictureTV: when Big Picture closes on the TV, Steam keeps a minimum window size that is too large for the desktop. Only Steam can fix it, so please do not report it here. Restarting Steam brings the window back to normal. To avoid the problem, leave game mode with the shortcut from the Hotkeys page: it brings your displays back first and closes Big Picture afterwards.

## Building from source

You need [Rust](https://rustup.rs) with the MSVC toolchain on Windows.

```
cargo build --release
```

The program is `target\release\BigPictureTV.exe`.

### Translations

Translations are the `.po` files in [`locales`](locales), which any gettext editor such as Poedit can open. Corrections from native speakers are welcome.

- **To add a language**, create `locales/<code>.po` from `locales/messages.pot` and add a line to the table in `src/l10n.rs`.
- **After changing a text in the code or in a `.xaml` file**, run `cargo test`. It updates `messages.pot` and lists what is missing in each language.

### Pull requests

Changes to `main` go through a pull request that is up to date with it. GitHub Actions runs the linter, the tests and, for the changed lines, [mutation tests](https://mutants.rs), and starts the program on Windows. All of it has to pass.

### Releases

Set the version in `Cargo.toml` and publish a release on GitHub with the matching tag, such as `v1.0.0`. GitHub Actions then builds the program and attaches it to the release a few minutes later. The repository needs the secret `UPDATE_SIGNING_KEY`: the private RSA key that belongs to `assets/update_key.pem`. Installed copies accept only updates signed with it.

### Technology

The app is written in Rust with a WinUI 3 interface. It talks to Windows directly and its only dependencies are Microsoft's `windows` crates. The look of the window is in the `.xaml` files in [`src/xaml`](src/xaml), which become part of the program.

## License

[GPL-3.0](LICENSE)
