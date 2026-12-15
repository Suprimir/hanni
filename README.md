# Hanni

Hanni is the working name of a local ebook manager inspired by Calibre.
The goal is to help you organize your books and prepare a copy for your
e-reader without having to look up which formats it supports.

**Status:** Product planning. There is no application to install yet.

See the [roadmap](ROADMAP.md) for the proposed MVP and how to verify it.

## Product vision

Someone who wants to read a book tonight may know their device but not the
difference between EPUB and PDF. Hanni should start with the device and
recommend a format only when a conversion is needed.

### The first workflow we want to test

1. Add a book and recognize it by its cover, title, and author.
2. Find it in the library and choose where to read it.
3. Copy the book directly if it is compatible. Otherwise, explain what
   conversion might change and suggest settings that work for the device.

Keep the original intact. Show where the copy will go and suggest a new
name if a file already exists. Let readers override the recommended settings.

### Accessibility and usability

Use everyday language and visible labels: “Add books” instead of “Import
resources.” If a step fails, preserve the work and offer a way forward.
Support keyboard navigation, visible focus, and screen reader labels.
Communicate progress and errors without relying on color alone.

### Evaluating the first prototype

Our next step is to choose a device and two formats. The platform and
technology stack are still open.

Give a new user a sample book and ask them to prepare a copy for their reader.
Avoid telling them which buttons to use. Watch where they hesitate. Check
that they can locate both files and open the copy on the target device.

Repeat with a keyboard alone, then with a screen reader. Include an incompatible
file and a folder without write permission to see whether the next step is clear.

## Privacy

Hanni is designed for offline use without telemetry. Read about
[local diagnostics and manual bug reports](PRIVACY.md) or
[report a vulnerability privately](SECURITY.md).

## Contributing

Start with the [contribution guide](CONTRIBUTING.md) and
[code of conduct](CODE_OF_CONDUCT.md). For implementation and review,
see the [coding style](CODE_STYLE.md).

- [Versioning and releases](CONTRIBUTING.md#versioning-and-releases)
- [Changelog](CHANGELOG.md)
- [Authors and contributors](AUTHORS.md)

## License

Copyright © 2026 Suprimir

Hanni is free software. You can redistribute it and/or modify it under the
terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later version.

Hanni is distributed without any warranty, including the implied warranties
of merchantability or fitness for a particular purpose. See the [license](LICENSE)
for details.

SPDX-License-Identifier: `GPL-3.0-or-later`
