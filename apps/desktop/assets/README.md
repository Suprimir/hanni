# Hanni desktop design — Library (proposal D)

The approved reference for the Rune and Rune Kit desktop application is a
library that opens directly to the user's books. Use the list by default.
Keep the controls quiet and consistent; let the covers supply most of the color.

![Light theme with library filters, a sortable list and the selected book's details](library-light.webp)

[Dark theme](library-dark.webp) · [Cover view](library-covers.webp) ·
[Compact layout](library-compact.webp)

These are prototype captures with sample editions from
[Standard Ebooks](https://standardebooks.org/). They define the visual
direction. The [roadmap](../../../ROADMAP.md) defines feature availability:
M1 opens books in an external reader; the sample reader is a design exercise.

## Layout and interaction

- Keep search and **Add books** visible in the toolbar. Show the
  [open-page mark](hanni.svg) beside the Hanni wordmark.
- Put library filters and authors on the left, with counts aligned on the right.
- In the center, pair each small cover with its title. Allow sorting by
  title, author and year. Show format and favorite state where space permits.
  Preserve selection and filters when switching between list and cover views.
- Update the right pane in place as selection changes. Show the full title,
  author, cover, actions and edition details. Let users hide the pane.
- At narrow widths, move filters into a drawer, then show details on demand.
  Stack author under title before removing columns. Keep search reachable.
- Support keyboard search, arrow navigation, Enter for details and Escape
  to return. Restore focus to the selected book. Expose selection, sort
  direction, favorite state and button names to screen readers.

## Color roles

| Role | Light | Dark |
| --- | --- | --- |
| Catalog | `#FFFEFA` | `#212422` |
| Navigation | `#F4F1E9` | `#191C1A` |
| Details and search | `#FAF8F2` | `#262925` |
| Divider | `#DFDDD4` | `#41443E` |
| Text | `#292C27` | `#F8F4E8` |
| Secondary text | `#626459` | `#BABEB1` |
| Primary action and selection edge | `#18574C` | `#9FD8BF` |
| Text on primary action | `#FFFEFA` | `#183129` |
| Selected book | `#E1EEE8` | `#30483F` |
| Hover | `#F4F4ED` | `#30332D` |
| Favorite | `#A24728` | `#FFAF80` |
| Keyboard focus | `#AB4117` | `#FFB382` |

## Typography and spacing

Use a local serif for the wordmark (28 px), library heading (27 px) and
detail title (24 px). Use the system sans for controls and rows: 15 px
semibold book titles, 14 px metadata and 13 px column headings. These are
starting sizes at default scale. Let rows grow with text size and wrapping.

Start with a 68 px toolbar, 70 px list rows and 36 × 54 px cover thumbnails.
Use thin dividers, modest 5–6 px control radii and a 3 px selection edge.
Keep the 2 px focus outline distinct from selection. Use brief, interruptible
140–180 ms transitions and respect reduced motion.
