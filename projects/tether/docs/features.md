# Features

## Adding devices

- **By cable to tetherd's machine.** Android phones and iPhones show up by themselves.
- **By cable to the browser's machine.** Through WebUSB, so Chromium browsers only. An iPhone is put
  in QuickTime mode while the page holds it, as tetherd does, so its sound plays in the page.
- **Over Wi-Fi.** Android only: by address, a pairing code, or a QR code the phone scans.
- **As an emulator.** tetherd creates Android emulators and can start them when it starts.

A new browser needs a setup code from tetherd's log, or approval from a browser that is already
trusted.

## Views

The device's screen sits beside every view, with touch, keyboard, sound, screenshots and recording.

| View        | What it does                                                           |
| ----------- | ---------------------------------------------------------------------- |
| Devices     | Lists, adds, starts, renames and removes devices.                      |
| Registry    | Holds uploaded app builds and installs them on devices.                |
| Apps        | Opens, stops, updates, clears and uninstalls a device's apps.          |
| Logs        | Follows logcat with filters, and an emulator's own output.             |
| Crashes     | Lists recorded crashes.                                                |
| Shell       | A terminal on the device.                                              |
| Files       | Browses, searches, uploads, downloads and edits files.                 |
| Database    | Reads an app's SQLite databases and preferences files, and runs SQL.   |
| Media       | The device's photos and videos.                                        |
| Clipboard   | Moves text between the device and the computer.                        |
| Camera      | Feeds an emulator's camera, or mirrors a phone's own.                  |
| Location    | Sets the device's location on a map and plays back GPX and KML routes. |
| Preferences | Device settings such as dark theme, text size and language.            |
| Access      | Trusted browsers, and browsers waiting for approval.                   |
| Network     | The connection between this browser and tetherd.                       |
| Events      | A log of what tetherd and its browsers did.                            |
| Settings    | The page's own theme, cache and allowed USB phones.                    |

## By kind of device

| Feature                               | Android phone            | Emulator | iPhone                                  |
| ------------------------------------- | ------------------------ | -------- | --------------------------------------- |
| Screen, sound, screenshots, recording | yes                      | yes      | yes                                     |
| Input                                 | yes                      | yes      | one finger, scrolling, buttons and keys |
| Rotation                              | yes                      | yes      | turns, no follow                        |
| Logs, Crashes                         | yes                      | yes      | yes                                     |
| Apps                                  | yes                      | yes      | list, open, stop, uninstall             |
| Shell                                 | yes                      | yes      | no                                      |
| Files                                 | no app data without root | yes      | media folder only                       |
| Database                              | no app data without root | yes      | development builds only                 |
| Location                              | yes                      | yes      | set, not read                           |
| Media                                 | yes                      | yes      | camera roll, view only                  |
| Clipboard                             | yes                      | yes      | no                                      |
| Camera                                | mirrors its own cameras  | fed      | no                                      |
| Preferences                           | no language without root | yes      | no                                      |

## Not built yet

- Linking more than one tetherd. The page has the controls, and they only say so.
- iOS apps and iPhone simulators.
- An iPhone over WebUSB needs tetherd running to install the developer disk image that Instruments
  (opening and stopping apps, Location) needs. WebUSB can only claim an iPhone that nothing else
  holds: not on macOS, where usbmuxd always holds it, and on Linux only while usbmuxd is not
  running.
- Builds other than APKs in the registry.
