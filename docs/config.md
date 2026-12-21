# Nimbeam settings

Open **Settings → General → config.json** to edit the file or reveal it in Finder. Changes normally appear within a second, even with Settings open. Start with `{}` for the defaults or try this example.

```json
{
  "agents": ["codex"],
  "prefs": {
    "theme": "dark",
    "text_size": 16,
    "send_with_cmd": true
  }
}
```

The file lives in Nimbeam’s data folder. Set `NIMBEAM_HOME` to choose another location.

| System | Default path |
| --- | --- |
| macOS | `~/Library/Application Support/Nimbeam/config.json` |
| Linux | `$XDG_STATE_HOME/Nimbeam/config.json` or `~/.local/state/Nimbeam/config.json` |
| Windows | `%LOCALAPPDATA%\Nimbeam\config.json` |

Use a regular UTF-8 JSON file up to 1 MiB. All top-level fields are optional. On first use without a file, Nimbeam enables agents used in existing threads. Agent names, themes and permission modes accept any letter case. Nimbeam writes them in lower case.

Nimbeam saves all known fields in a fixed order and preserves unknown fields. If you edit different settings in both places, Nimbeam combines the changes. If both change the same field, the Settings choice wins and Nimbeam tells you. Each array counts as one field.

An invalid value falls back to its default. If the JSON cannot be parsed, Nimbeam points to the line and pauses saves. Fix the file to resume, or choose **Restore last good** in General to replace it with the last working settings. Nimbeam keeps `config.json.last-good` for recovery across restarts. If there is no recovery copy, it uses the initial settings.

## Fields

| Name | Type | Default | Purpose |
| --- | --- | --- | --- |
| `$schema` | string | Absent | Optional schema location for the editor. |
| `agents` | agent[] | `[]` | Agents enabled in Nimbeam. |
| `accounts` | account[] | `[]` | Extra accounts for installed agents. |
| `prefs` | object | `{}` | Window, conversation and notification preferences. |
| `choices` | choice[] | `[]` | Default model and effort for each agent. |
| `favourites` | choice[] | `[]` | Starred models. |
| `appearance` | object | `{}` | Colours, fonts and measurements. |
| `pictures` | object | `{}` | Picture preferences. |
| `shortcuts` | object | `{}` | Keyboard shortcuts. |

Point `$schema` at a local copy of [config.schema.json](config.schema.json) for editor validation. Nimbeam only writes this field if you supplied it.

Agent names are `claude`, `codex`, `antigravity`, `opencode`, `gemini`, `copilot`, `grok`, `deepseek`, `workbuddy`, `kimi`, `qwen`, `qoder`, `trae`, `minimax`, `pi`.

## Accounts and model choices

| Name | Type | Default | Purpose |
| --- | --- | --- | --- |
| `accounts[].id` | integer | Required | Unique account number from 1 to 72057594037927934. Keep it unchanged to retain the account association. |
| `accounts[].agent` | string | Required | Agent that owns the account. |
| `accounts[].name` | string | Required | Account name shown in Nimbeam. |
| `choices[].agent`, `favourites[].agent` | string | Required | Agent that offers the model. |
| `choices[].model`, `favourites[].model` | string | `""` | Model identifier. Empty leaves the choice to the agent. |
| `choices[].effort`, `favourites[].effort` | string | `""` | Effort level. Empty leaves the choice to the agent. |

## Preferences

| Name in `prefs` | Type | Default | Purpose |
| --- | --- | --- | --- |
| `theme` | string | `"system"` | Follow the system or choose light or dark windows. `system`, `light`, `dark`. |
| `text_size` | integer | `14` | Set conversation text to 12 through 18 points. |
| `split_diff` | boolean | `false` | Show changes side by side when the review is wide enough. |
| `folder` | string | `""` | Choose a folder for new threads. An empty string uses the last folder. |
| `mode` | string | `"ask"` | Choose the permission mode for new threads. Auto requires agent support. `readonly`, `ask`, `auto`. |
| `allow_bypass` | boolean | `false` | Offer Bypass for individual threads. It lets agents act without asking. |
| `send_with_cmd` | boolean | `false` | Send with Command Return and use Return for a new line. |
| `editor` | string | `""` | Name the app for opening files and folders. An empty string uses the system default. |
| `folded` | string[] | `[]` | Keep these folder paths collapsed in the Timeline. |
| `confirm_delete` | boolean | `true` | Ask before deleting threads or discarding changes. |
| `confirm_quit` | boolean | `true` | Ask before quitting while agents are running. |
| `notify_asks` | boolean | `true` | Send a notification when an agent needs an answer. |
| `notify_ends` | boolean | `true` | Send a notification when work finishes or stops with an error. |
| `badge` | boolean | `true` | Show the unread thread count on the Dock icon. |

Older files may use `prefs.edits` instead of `prefs.mode`. The boolean values `true` and `false` select `ask` and `readonly` respectively.

## Appearance

| Name in `appearance` | Type | Default | Purpose |
| --- | --- | --- | --- |
| `light_theme`, `dark_theme` | string | `"Nimbeam"` | Theme of light and of dark windows. `Nimbeam`, `Paper`, `High Contrast`, `Nord`, `Gruvbox`, `Solarized`, `Catppuccin` or the name of your own theme. |
| `colors.light`, `colors.dark` | object | `{}` | Replace single colors of the theme, such as `"accent": "#205bd5"`. |
| `interface_font`, `text_font`, `code_font` | string | `""` | Font family or path to a font file. An empty string uses the system font. |
| `interface_size` | integer | `13` | Interface text, 11 through 15 points. |
| `code_size` | integer | `13` | Code, 11 through 17 points. |
| `line_height` | number | `1.0` | Line distance of the conversation as a factor, 0.95 through 1.4. |
| `sidebar_width` | integer | `232` | 200 through 280 points. |
| `column_width` | integer | `720` | Widest conversation, 440 through 1440 points. |
| `corner_radius` | number | `1.0` | Corner radius as a factor, 0 through 1.5. |
| `density` | string | `"normal"` | `compact`, `normal`, `roomy`. |
| `reduce_motion` | boolean or string | `"system"` | `true`, `false` or `"system"`. |

Colors are `#rrggbb` or `#rrggbbaa`. Their names are `background`, `sidebar`, `hover`, `line`, `switch_off`, `text`, `text_hover`, `text_soft`, `text_faint`, `accent`, `bypass`, `danger`, `success`, `warning`, `added`, `removed`, `syntax_type`, `syntax_call`, `syntax_keyword`, `syntax_literal`, `syntax_number`, `switch_knob`, `shade_1`, `shade_2`, `shade_3`, `shade_4`, `shade_5`, `shade_6`, `shade_7`, `shade_8`.

Your own theme is a file `themes/<name>.json` in the data folder. `base` names the built-in theme that fills the missing colors.

```json
{
  "base": "Nord",
  "light": { "accent": "#7a3e9d" },
  "dark": { "background": "#101216", "accent": "#c792ea" }
}
```

## Pictures

| Name in `pictures` | Type | Default | Purpose |
| --- | --- | --- | --- |
| `background`, `background_dark` | string | `""` | Path to the background picture. The second one is used in dark windows. |
| `background_fit` | string | `"cover"` | `cover`, `contain`, `tile`, `center`. |
| `background_opacity` | number | `0.12` | 0 through 1. |
| `background_blur` | number | `0` | 0 through 100 points. |
| `background_area` | string | `"conversation"` | `conversation` or `window`, which includes the sidebar and the settings. |
| `welcome` | string | `""` | Picture in place of the name on the start page. |
| `welcome_text` | string | `""` | Text in place of the tagline. |
| `agents` | object | `{}` | Picture for an agent, such as `"Codex": "pictures/codex.png"`. |

Paths may start with `~` or be relative to the data folder. PNG, JPEG and WebP work everywhere, HEIC on macOS. A picture may have up to 8192 by 8192 pixels and 64 MB.

## Shortcuts

`shortcuts` maps a command to a key, a list of keys or `""` for none. A command that is missing keeps its default.

```json
{
  "shortcuts": {
    "new_thread": "mod+n",
    "archive_thread": ["mod+shift+a", "mod+backspace"],
    "find": ""
  }
}
```

A key consists of `mod`, `cmd`, `ctrl`, `alt` or `shift` and a character or one of `enter`, `tab`, `escape`, `backspace`, `space`, `insert`, `delete`, `home`, `end`, `pageup`, `pagedown`, `left`, `right`, `up`, `down`, `f1` through `f12`. `mod` is Command on macOS and Control elsewhere.

| Command | Default | Purpose |
| --- | --- | --- |
| `new_thread` | `mod+n` | New thread |
| `search` | `mod+k` | Search threads |
| `settings` | `mod+,` | Settings |
| `toggle_sidebar` | `mod+b` | Show or hide sidebar |
| `toggle_terminal` | ``ctrl+` `` | Show or hide terminal |
| `toggle_theme` | None | Switch theme |
| `close_or_stop` | `escape` | Close or stop |
| `archive_thread` | `mod+shift+a` | Archive thread |
| `previous_thread` | `mod+shift+[` | Previous thread |
| `next_thread` | `mod+shift+]` | Next thread |
| `next_question` | `mod+shift+j` | Next question in another thread, oldest first |
| `undo` | `mod+z` | Undo |
| `settle` | None | Settle |
| `snooze` | None | Snooze |
| `stop` | None | Stop |
| `changes` | None | Changes |
| `files` | None | Folder actions |
| `copy` | `mod+c` | Copy selected text |
| `copy_last_reply` | None | Copy last reply |
| `send` | `enter`, `mod+enter` | Send |
| `new_line` | `shift+enter`, `alt+enter` | New line |
| `send_background` | `mod+alt+enter` | Send in background |
| `next_mode` | `shift+tab` | Next permission mode |
| `previous_prompt` | `up` | Previous prompt |
| `next_prompt` | `down` | Next prompt |
| `model_menu` | `mod+shift+m` | Model and effort |
| `orchestra` | None | Orchestra |
| `attach` | None | Attach files |
| `cue` | None | Cue |
| `find` | `mod+f` | Find in thread |
| `find_next` | `mod+g` | Next match |
| `find_previous` | `mod+shift+g` | Previous match |
| `open_editor` | `mod+o` | Open in editor |
| `save` | `mod+s` | Save |
| `close_file` | `mod+w` | Close file |
| `file_toolbar` | `ctrl+tab` | Focus file toolbar |
| `page_up` | `pageup` | Previous page of changes |
| `page_down` | `pagedown` | Next page of changes |
| `field_confirm` | `enter` | Confirm field or find next |
| `field_previous` | `shift+enter` | Find previous in field |
| `menu_expand` | `right` | Open submenu |
| `menu_next` | `tab` | Next control |
| `menu_previous` | `shift+tab` | Previous control |
| `menu_up` | `up` | Move up |
| `menu_down` | `down` | Move down |
| `menu_page_up` | `pageup` | Previous results |
| `menu_page_down` | `pagedown` | Next results |
| `menu_first` | `home` | First result |
| `menu_last` | `end` | Last result |
| `menu_open` | `enter` | Open result |
| `settings_general` | None | Settings / General |
| `settings_appearance` | None | Settings / Appearance |
| `settings_agents` | None | Settings / Agents |
| `settings_notifications` | None | Settings / Notifications |
| `settings_shortcuts` | None | Settings / Shortcuts |
| `settings_archive` | None | Settings / Archive |
| `settings_about` | None | Settings / About |
