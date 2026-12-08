# Changelog

What changed in each version of MultiZilla. The newest version is at the top.
Everything MultiZilla can do now is listed in [docs/features.md](docs/features.md).

## 0.4.0 (2026-12-08)

A rewrite: the Python program is replaced by a Tauri app, with a Rust backend and a Svelte interface.
Settings, the Telegram API key and the Discord login carry over; you log in to Telegram once more.

### Added

- Ready-made packages for Windows, macOS and Linux on the [Releases](https://github.com/Smile4ever/MultiZilla/releases) page.
- IRC next to Telegram and Discord: several servers, TLS, SASL login, reconnecting, channels and private chats, member lists and topics. Set up in the settings wizard and in *Preferences › Accounts › IRC*.
- Matrix as a built-in plugin, with login via the browser (GitHub, Google, Apple, …) or with a password.
- *MultiZilla › Add an account…*: every kind of account in one dialog (Telegram, Discord, Matrix, IRC, plugins), connected at once.
- More than one Matrix account (or account of another plugin) side by side; *Add an account* asks whether you want one more or want to start over.
- *Chat › Join a group or channel…*: one dialog for every network, with a search box: Telegram's public groups and channels, an IRC server's channel list, a Matrix server's public rooms, or a Discord invite. A click joins. It replaces the separate *Find channels* item; `/join` without a name and `/channels` open it too.
- *Join a group or channel* suggests Matrix servers with public rooms (mozilla.org, gnome.org, fedoraproject.org, tchncs.de, …); a server that your own homeserver can't list is asked directly.
- Translations into German, French, Spanish, Italian, Portuguese, Polish, Russian, Turkish and Chinese (simplified), next to English and Dutch.
- MultiZilla's own notification window, as an alternative to Windows' notifications; notifications show the sender's photo, and clicking one opens the chat.
- Unread count on the taskbar button.
- The chat names that `/list` shows are links: click one to open that chat.
- IRC and Matrix messages are kept on this computer (the last 500 of each chat), so they are still there after a restart; switch it off in *Preferences › General*. When you last wrote to someone is kept too, for every network.
- *Notify when online* can be filled in from Preferences too: type a name and pick the person.
- The friends map opens in a tab of its own instead of a window on top.
- Preferences open in a tab of its own (⚙) instead of a window on top, so the chats and questions stay in reach while you change settings.
- Friends are sorted by when you last sent them something, the most recent on top; groups by their last message. Or everything alphabetically: *Preferences › General* or *View › Sort alphabetically*. Pinned chats always stay on top.
- Notifications for group and channel messages: for every message or only when you are mentioned, in *Preferences › Notifications*, and per group with a right-click in the list.
- `/join` on Telegram only opens a group or channel you are in; any other asks first. It no longer opens a private chat or a chat whose title merely contains the text.
- Adding an account that is already in MultiZilla (Telegram, Matrix) is refused: that login is signed out again, with a word why.
- Matrix: `/join #room` without a server looks for that room on the server of the room you are in, on your own and on the suggested servers; found on more than one, MultiZilla asks which you mean. A `#name` never goes to Telegram.
- Tab history: clicking the tab you are in goes back to the one before; *Tabs › Go back* / *Go forward* (Alt+← / Alt+→, the mouse's back and forward buttons) and the tabs you looked at lately in the Tabs menu.
- An error shown in the MultiZilla tab brings you to that tab (*Go back* returns).
- Select several tabs (Ctrl+click) to close, pin or mark them read together; tabs you haven't looked at for a while can close by themselves.
- Packages for Windows (NSIS setup), macOS (app, DMG) and Linux (AppImage, .deb, .rpm), and a Flatpak.
- Screenshots for the documentation from demo mode (`tools/screenshots.mjs`).

### Changed

- Discord: `/whois`, `/query` and `/kick` find people by @username, display name or server nickname among everyone Discord knows (friends, members of your servers), not only people you have a private chat with. When nobody matches, the message names who was searched.
- Messages about what isn't possible name the action and the network ("Editing a message is not possible on IRC.") instead of a bare "Not possible"; the same in demo mode.
- Telegram groups that no longer exist, that you were removed from or that became a supergroup disappear from the list, here and in Telegram's local data. *Leave…* on such a group now removes it instead of failing.
- Telegram goes through TDLib instead of Telethon; TDLib is built into the program.
- The whole window is one web page in the system WebView (WebView2, WebKit) instead of wxPython.
- The Discord page runs in a hidden window of MultiZilla and can only report to it.
- Translations are read from the `.po` files as they are; no `.mo` files.
- Matrix rooms take the unread count from the server: a room read in MultiZilla or on another device no longer stays unread.
- Coming back to MultiZilla marks what arrived meanwhile in the open chat as read.
- Removing an account works the same everywhere. *Preferences › Networks & accounts* lists every account (each Telegram account, Discord, each IRC server, each Matrix or plugin account) with *Manage* and *Remove…*; the question below the row says what goes and what stays, and stays until you answer. *Remove account…* replaces *Log out*: it logs out at the service and forgets the session, chats and settings on this computer. *Disconnect* is for a while and keeps everything. `/logout` in a chat asks to remove that chat's account.
- Telegram: an account that is not in use can be removed too, and is logged out at Telegram as well, so it doesn't linger in Telegram's list of devices.
- IRC: removing a server takes effect at once (no more *Save and connect* afterwards), and its channels and kept messages are forgotten.
- A new plugin in the plugins folder of the settings no longer starts by itself: MultiZilla asks first whether to activate it, and then offers to add an account. Plugins that the installer put next to the program start as before. When a plugin is updated, the MultiZilla tab says so.
- Actions that worked but showed nothing now confirm it, and update the list you are looking at: unblocking someone (*Preferences › Telegram › Blocked*), ending a session, privacy settings, kick and ban, renaming, invites, and more.

### Removed

- The Python version. Its last state is on the branch `discord-accounts` (commit `f99f4b3`).

## 0.3

The Python version (wxPython and Telethon), in the style of ChatZilla.

- Telegram: chats, messages, photos, videos, voice messages, stickers, polls, stories, forum topics, several accounts.
- Discord next to Telegram, through the real Discord web app in a hidden window.
- Friends, acquaintances and groups in the sidebar; tabs at the bottom; the ChatZilla message window.
- Google Contacts import and a friends map.
- English and Dutch.
