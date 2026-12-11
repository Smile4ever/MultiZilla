# Themes

A theme sets MultiZilla's colours. *Preferences › Themes* shows the three built-in colour
schemes (Default, Dark, Light) and every theme it finds, each as a small picture in its own
colours; a click switches to it. `/theme <name>` (or `/motif`) does the same from the input
line.

## Where themes live

A theme is a folder with a `theme.json`, in the `themes` folder of the settings folder
(`%APPDATA%\MultiZilla\themes` on Windows; *Open the themes folder* on the Themes page makes
it) or next to `multizilla.exe`. MultiZilla reads them at the start and when you click
*Look for new themes*. A theme with the same `id` in the settings folder wins.

## theme.json

```json
{
  "id": "nord",
  "name": "Nord",
  "version": "1.0",
  "author": "You",
  "description": "Arctic blue",
  "base": "dark",
  "colors": {
    "bg": "#2e3440",
    "fg": "#d8dee9",
    "list-bg": "#3b4252",
    "panel": "#3b4252",
    "tabbar": "#2e3440",
    "tab": "#3b4252",
    "tab-sel": "#434c5e",
    "accent": "#88c0d0",
    "link": "#81a1c1",
    "select": "#434c5e",
    "selection": "#4c566a"
  },
  "css": "extra.css"
}
```

- **`id`**: lowercase letters, digits, `-` and `_`; without one, the folder's name.
- **`base`**: the built-in scheme the theme starts from, `default`, `dark` or `light`. It
  decides everything the theme doesn't set, and whether the window's own parts (scroll bars,
  form fields) are light or dark.
- **`colors`**: CSS variables of `src/app.css`, with or without `--`, each with a colour:
  `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(…)`, `rgba(…)`, `hsl(…)` or `hsla(…)`. The variables:
  `bg`, `fg` (the conversation), `list-bg`, `list-fg`, `list-off` (the chat list), `panel`,
  `strip`, `sep` (dividers), `tabbar`, `tab`, `tab-sel`, `tab-fg`, `activity`, `attention`
  (tab colours), `header-bg`, `header-lab`, `header-val` (chat header), `input-bg`,
  `input-fg`, `accent`, `select`, `selection` (selected text), `link`, `error`, `info`,
  `join`, `part`, `time`, `quote`, `hilite` (mentions), `nickcol`, `nick-self`, and `p0` to
  `p8` (the colours of people's names). Anything else is refused.
- **`css`** (optional): a style sheet in the theme's folder, for what colours alone can't
  do, up to 64 KB. It may not load anything: `url(` and `@import` are refused.

A theme that MultiZilla refuses is named on the Themes page, with what is wrong with it.
