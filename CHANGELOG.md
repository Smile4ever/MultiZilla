# Changelog

What changed in each version of MultiZilla. The newest version is at the top.
Everything MultiZilla can do now is listed in [docs/features.md](docs/features.md).

## Not released yet

### Added

- IRC: when you leave a channel (`/part`, `/delete` or *Leave…* in the chat list), MultiZilla asks whether to open it again the next time it starts, and puts it in or takes it out of the server's channels in Preferences.

### Fixed

- IRC: a channel you take out of a server's channels in Preferences is closed as well when you save: its tab and its row in the chat list go.
- IRC: a channel you left no longer comes back by itself when the connection drops and returns.
- Windows: shutting down or restarting the PC while MultiZilla runs no longer shows *taskkill.exe - Application Error (0xc0000142)*. MultiZilla now ends its network programs itself, and doesn't start one again while Windows is shutting down. That window also kept MultiZilla from closing and from saving the last messages.

## 0.7.1 (2026-12-28)

### Fixed

- Android: notifications work. MultiZilla asks for permission to show them (Android 13 and up drops them silently until you allow them) and keeps running in the background with a quiet notification of its own, *MultiZilla stays connected to your chats*, so messages and their notifications keep coming after you leave the app. Swiping MultiZilla away from the recent apps stops it.
- Android: opening a chat no longer pops up the keyboard; it comes when you tap the input line.
- A ➤ button beside the input line sends what you typed, or the voice message you are recording, on the desktop too (Enter still sends there). It is dimmed while there is nothing to send.
- Android: Enter makes a new line (➤ sends), and the keyboard stays open after sending. While recording a voice message, ✕ cancels it.
- Android: with the keyboard open, the tab bar and status bar make way for the chat.
- Android: a long press on a message, a chat, a tab or a member opens its menu from the bottom of the screen, with rows big enough for a finger; for a message with the quick reactions on top. A tap beside it or Back closes it.
- Android: one bar at the top instead of two. In a conversation it holds ← (back to the chat list), the chat's photo and name, the call buttons and search; a tap on the name shows who someone is or who is in the group. Behind ⋮ come the things to do with the open chat first (shared media, topics, members, manage, mute, close the tab), then the menus, with only what is possible at that moment. The pinned message has a line of its own under the bar.
- Android: text, buttons, fields, checkboxes and the chat list have the size of other phone apps. In the chat list the network and the last message stand under the name. The network states show with the chat list only, so a conversation gets more room.
- Android: the bars around the app (clock, navigation) have MultiZilla's own colour, also with a dark theme.
- Android: *Members* opens a group's members; on a phone the button did nothing. A tap on someone opens their menu.
- Android: the tabs slide with your finger, and tapping the open chat again in the list or the tab bar shows it. Closing a chat's tab brings you back to the chat list.
- *Copy link* in a message's menu copies the link in that message: the one you right-click (or press long), or the only one in it. The link to the message itself is now *Copy message link*, and only there where such a link exists: Telegram has none for private chats and basic groups, and said so with an error.
- Going from a conversation to the chat list on a phone (or in a narrow window) no longer loses the message you were typing.
- Android: a long press in a text field shows Android's own menu with *Paste* and its selection handles. Back also closes a question and an open list, and clears the search field of the chat list.
- Android: in the picture viewer a swipe left or right goes to the next picture and a swipe down closes it; a picture gets the full width.
- Android: on a tablet or a phone on its side, the chat list next to the conversation leaves enough room for the messages.
- Discord no longer opens its login page by itself at every start when you aren't logged in (on Android it covered MultiZilla). Its status says where to log in: *MultiZilla › Add an account… › Discord*.
- Discord: channels of a server that you have no access to no longer appear in the chat list as *#\_\_\_hidden\_\_\_*. When you get access to a channel it appears by itself, and when you lose it the channel goes.
- Android: the chat list is one list, as the narrow window always shows it.
- Android: the emoji picker fills the screen and leaves out emoji the phone can't draw.
- Forwarding a message to one chat opens that chat, so you see it arrive. To several chats you stay where you were. Only the chats it really reached are counted.
- Adding an account: the labels sit in one column and the fields beside them line up with the buttons below, also under *More settings*. On a phone each label is above its field.
- Emoji made of several parts (❤️‍🔥, 😶‍🌫️, skin tones, hair colours) show as one emoji instead of falling apart, on Windows too.

## 0.7.0 (2026-12-24)

### Added

- Telegram calls with one person, with sound (experimental: it may work, or it may not). 📞 in a person's chat or `/call` calls; a call coming in rings in the bar above the input line with *Answer* and *Decline*, then *Mute* and *Hang up*. MultiZilla speaks the call protocol of Telegram's own apps itself, through Telegram's servers, with your default microphone and speakers, and cancels the echo of your speakers. Video calls and group calls don't work yet, and not on Android.
- IRC: your real name, per server in Preferences (it was always *MultiZilla*), and `/setname <real name>` changes it while connected on servers with IRCv3 `setname`, until MultiZilla closes.
- Signal: privacy on its page in Preferences, as in Signal › Settings › Privacy: read receipts, typing indicators, link previews, sealed sender indicators, who sees your phone number and who finds you by it. They are kept with Signal for all your devices, so the phone shows the same. With typing indicators off, MultiZilla no longer shows or sends typing on Signal. The page lists your linked devices too (only the phone can unlink one).
- Discord: your profile photo (`/photo`, *Change photo…* on Discord's page in Preferences) and a group DM's icon (*Manage*). A bot's own buttons under its messages work too, not only link buttons.
- Matrix: stickers from the picker (Ctrl+E, `/sticker`), from the image packs that Cinny, FluffyChat and Nheko keep (MSC2545): your own, the rooms' packs you chose, and those of the room you are in.
- Matrix: ending another session on Matrix's page in Preferences. When the homeserver wants you to confirm it's you, its own page for that opens in a window (your password, or single sign-on); the session ends once you did. A homeserver with an account page of its own (MAS) opens that page in your browser instead.
- Signal (experimental: it may work, or it may not): *MultiZilla › Add an account… › Signal* links MultiZilla to Signal on your phone as one of its devices, with a QR code, as Signal Desktop does. People and groups appear as chats; you can send, reply, edit, delete and react, with formatting and mentions, and pictures, GIFs and stickers show in the chat, and you can send files. Choose *Transfer message history* on the phone while linking and your earlier messages come along. Read receipts go out when they are on in Signal, and what you read in MultiZilla is read on your phone too. You see when someone types, and reactions stay on their messages when you open a chat again. You can record and send voice messages, and `/autodelete 1d`, `1w` or `off` sets disappearing messages for a person or a group; disappearing messages go from MultiZilla too when their time is up. Polls (`/poll`, voting, ending), pinned messages, mentions of group members (`@name`), shared contacts, search and shared media, `/whois` and `/nick` work too, and so does managing a group: its name and description, removing, banning and inviting people, admins, an invite link and leaving; what others change in a group shows as Signal says it. Calls with one person work, with sound: 📞 in the chat's header or `/call` calls, and a call coming in rings in a bar above the input line with *Answer* and *Decline*, then *Mute* and *Hang up*. It uses Signal's own call library (RingRTC) with your default microphone and speakers.
- Signal: video calls with one person. 📹 in the chat's header or `/call video` starts one; a video call coming in can be answered with video or with *Sound only*. The other side's camera shows under the call bar and yours small in its corner, and the camera button turns yours on or off during a call.
- Signal: group calls, with sound and video. 📞 or `/call` in a group starts its call or joins the one going on, and a group call ringing you rings in the call bar. It shows who is in the call, and the cameras that are on as tiles under the bar.
- Signal: stories. *Chat › Stories* shows the pictures and videos people and groups posted in the last day, next to Telegram's; one you watched counts as seen. Posting a story from MultiZilla doesn't work yet.
- Signal: a group's photo, in *Manage*: *Choose a picture…* makes it small, as Signal's apps do, and sets it for everyone in the group.
- Signal: archiving, pinning and muting chats (a chat's menu, `/archive`, `/pin`, `/mute`). They are kept where Signal keeps them for all your devices, so your phone archives, pins and mutes the same chats, and what you change on the phone shows in MultiZilla. Signal pins at most four chats.
- Signal: *Chat › New group* makes a Signal group too, and `/join` with a group link (`https://signal.group/#…`) joins it, or asks to when its admins approve new members.
- Plugins are plug and play: a network plugin describes its login (the fields, the ways to log in, a QR code it sends) and its rooms (a directory, servers, which names `/join` sends to it) in its `plugin.json`, and *Add an account*, *Join a group or channel* and `/join` follow that. Matrix and Signal need nothing in MultiZilla itself any more; see docs/plugins/README.md.
- MultiZilla for Android (experimental: it may work, or it may not): every release has an APK for phones and tablets (`arm64-v8a`) and one for the emulator and Chromebooks (`x86_64`). Telegram, Discord, Matrix and IRC work as on the desktop. On a narrow screen the chat list fills the screen, choosing a chat shows the conversation, and ☰ or the back button goes back to the list. Discord always connects directly there; its window only opens to log in, for a captcha or a call. Telegram's login starts there with your phone number and a code instead of a QR code you can't scan with the same phone.
- Windows: MultiZilla starts when you sign in to Windows, on by default; *Preferences › General* switches it off. The uninstaller removes it again.
- MultiZilla looks on GitHub once a day for a newer version, and says so in its own tab with a link to the release (it doesn't download or install anything itself). *About MultiZilla* has a button *Check for a new version*, and *Preferences › General* switches the daily look off.
- The chat list stays manageable with hundreds of groups. Groups you haven't opened for four weeks fold away under *► Rarely read (n)*, as archived chats do; a mention, one of your keywords or opening the group brings it back up (*Preferences › Appearance › Chat list* sets the number of days, 0 switches it off). The channels of a Discord server stand together under that server, folded, as in Discord; a click unfolds them.
- Matrix: online status of the people you chat with (where the homeserver shares it), also for `/notify`, and `/away` and `/back`. Search finds Matrix messages too, in all chats and in one room, and *Shared media* works for a room. Pinning a room uses Element's favourites, both ways. `/query @name:server` opens or starts a direct chat, `/block` ignores someone, `/location` sends a location and `/photo` changes your avatar.
- Discord: the member list of a server channel, the way Discord's app gets it: the first hundred people, with who is online and the owner, and the menu to message, look up or block them. This works when Discord connects directly (*Preferences › Discord*).
- Discord: the threads you are in appear as chats of their server, named after their channel (`#general › the thread`), and a thread you start or join in Discord's app appears right away; leaving one removes it. New channels of a server appear without restarting too. This works when Discord connects directly (*Preferences › Discord*).
- IRC: files with DCC. A file someone offers shows in your chat with them; a click receives it (into the plugin's own folder) and opens it, also when they offer it with passive DCC. A file you send in a private chat (📎, drag and drop, paste) goes with DCC SEND; when this computer is behind a router, MultiZilla offers it with passive DCC, so that the other side's client connects to you the other way round. A line in the chat says when the file arrived, or why it didn't. History: the docs said IRC keeps only this session's messages, but MultiZilla already keeps the last 500 per chat across restarts.
- Matrix: messages in a thread show as answers to the thread's first message, and replying to one of them answers in that thread, as Element does (before, such a reply landed in the room itself).
- Matrix: spaces become folders. The rooms of a space stand together under the space's name in the folder list above the chat list, and the space itself no longer shows as an empty chat.
- Telegram: `/secret` starts a secret chat (end-to-end encrypted, on this computer only) with the person of the chat you are in, or `/secret name` with someone else.
- Signal: blocking people and groups, from the member list or a message's menu, with the list of blocked people on Signal's page in Preferences. It is the same list as on your phone, both ways, and messages from someone you blocked no longer show. Matrix's page in Preferences lists the people you ignore too.
- Stickers and GIFs from the picker (Ctrl+E, `/sticker`, `/gif`) on Discord too: the stickers of the server you are in and Discord's own packs (another server's need Nitro, as in Discord), and GIFs as Discord's picker finds them, trending or by a search. Signal sends stickers too: your installed packs and the packs of stickers you saw in chats.
- Matrix: polls, as Element makes them. They show with their votes, also in older messages, and you can vote, take your vote back and end your own poll; `/poll` makes one (with `-m`, several answers).
- Discord: `/silent` (or `@silent` at the start, as in Discord) sends without a notification.
- Signal: your profile's name and about on its page in Preferences, and `/bio` for the about. `/photo` and *Change photo…* there set your profile photo, the same on your phone.
- *Chat › New group* makes a Discord group DM or a Matrix room too (choose the network at the top when you have several), and + in the member list adds people to a Discord group DM or a Matrix room.
- Discord's active sessions on its page in Preferences, where you can end one; Matrix lists its sessions (devices) there too.
- Discord: several accounts at once. *MultiZilla › Add an account… › Discord › Add one more account* opens a Discord login window of its own for the new account; both stay connected and their chats sit side by side, each with its own page in Preferences and its own folders (direct messages, servers) in the chat list. A server you are in with both accounts appears twice, once per account.
- Blocking someone from the member list, or from the menu of one of their messages (Telegram, Discord, Matrix). On Discord, *Who is it?* says whether someone is blocked, and the list of blocked people in Preferences follows what you block or unblock in Discord's own app.
- Telegram: `/autodelete 1d`, `1w`, `30d` or `off` sets how long messages in a chat stay before they disappear.
- Matrix: reactions show, from others and your own, also on older messages, and you can take yours back (they didn't show at all before). Sending files and pictures (📎, drag and drop, paste) with a caption, and voice messages with a waveform as Element shows them. You see when someone types. The member list shows owners and admins. `/kick`, `/ban`, `/unban`, `/op`, `/deop`, `/topic`, `/title` and `/invite` work in a room, pinning a message works and the header shows the pinned message, and `/nick` changes your display name (it changed your Discord name before).
- IRC: more of IRCv3, on servers that have it (Ergo, soju and other modern ones). Opening a chat fetches its history from the server, and scrolling up fetches older messages (`chathistory`), so a channel no longer starts empty. You see who is typing and others see you typing (`+typing`). Reading a chat on another client of yours marks it read here too, and the other way round (`read-marker`). Deleting your message removes it for everyone (`message-redaction`). Your messages come back from the server with its id (`echo-message`), so reactions and replies to them work, and messages you send from another client of yours appear here too.
- IRC: `/away` and `/back`, `/ctcp` (`/ctcp nick PING` shows the lag), `/notice`, `/mode`, `/bans`, and `/kick`, `/ban`, `/unban`, `/op`, `/deop` and `/topic` now work on IRC too. Any other /command in an IRC chat goes to the server as it is (`/who`, `/motd`, …) instead of into the channel as text; the answer appears in the *MultiZilla* tab. `/join #channel key` joins a channel with a key.
- IRC: *Who is it?* and `/whois` show what the server knows (real name, user@host, account, server, channels, idle time, away message) instead of only the nick. The member list shows away people as offline, and on joining a channel a line says the topic and who set it.
- IRC: several hosts for one server, separated by commas in *Preferences › Networks & accounts › IRC*; when one can't be reached, the next is tried. Servers with IRCv3 server-time (bouncers such as ZNC) give messages their real time.
- `/notify` works on IRC: MultiZilla tells you when someone on your list comes online. It uses the server's MONITOR where there is one, and otherwise asks every minute; the people you have a private chat with get a green dot in the list when they are online.
- irc:// and ircs:// links (IRC channels on web pages) open in MultiZilla: the channel or person on a server you have, or *Add an account* filled in for a server you don't have yet. On Windows the installer asks once whether MultiZilla should open such links; *Preferences › Networks & accounts › IRC* switches it later.
- The *MultiZilla* tab shows at the top which plugins you use, each with its version, a dot for whether it is connected, and as whom; a click opens its page in Preferences. Every line in the tab starts with a label saying who said it, MultiZilla or a plugin, with its version.
- Reacting with an emoji on IRC. On servers with IRCv3 message tags it is a real reaction (`+draft/react`) that other modern IRC clients show under the message, and you see theirs too; on servers without (Libera, OFTC) it goes out as a short message, `nick: 👍`. It used to say "Reacting with an emoji is not possible on IRC".
- Right-click a Discord server or *Rarely read* in the chat list to mark all of its chats as read, or to mute or unmute them all, without opening them one by one.
- A tab shows three moving dots while someone types in its conversation, so you see it without opening the tab; its tooltip says who.

### Fixed

- Notifications no longer show messages you already read elsewhere. After a start or a reconnect, Telegram's messages that you read on your phone meanwhile gave a notification each; now MultiZilla waits a moment for the network to say they were read. And when you read a chat on another device, its notification goes away, also from Windows' notification centre.
- Telegram: the laughing (😂) and surprised (😮) quick reactions failed with "the reaction isn't available for the message": Telegram has no such reactions. They now give the nearest one the chat allows (🤣 or 😁, 😱 or 🤯).
- Telegram: `/op`, `/deop`, `/kick` and `/ban` with a name looked for that name in all your chats and on all of Telegram, not among the members of the group, so they could hit someone else or seem to do nothing. They now take the member of the group with that name or @username, say so when nobody in the group is called that, and list the names when several are. `/unban` still finds people who are no longer in the group.
- Discord: a chat that was open no longer misses the messages that came while Discord wasn't connected (MultiZilla starting, sleep, a new connection). Once Discord is connected again, every open chat fetches its newest messages; a chat opened before Discord was ready no longer stays empty.
- Android: *Help › Open log file* and *Open settings file*, and opening a downloaded file or photo in another app, gave "Cannot construct instance of `app.tauri.opener.OpenArgs`". The file now opens in the app you choose. A folder can't be opened on Android: that now says so.
- Menus on a phone fell partly off the screen (*Tabs* and *Help* on the right, the long *Chat* menu at the bottom). A menu now moves left to fit and scrolls when it is too long; on a touch screen it leaves out the keyboard shortcuts, and the menu bar takes a second line when its names don't fit on one.
- Unpinning a message (Discord, Telegram) left it as the pinned message above the chat until you opened the chat again. The header now follows right away: after unpinning it shows the pin that is left, if any, and a message pinned by you or someone else shows up there at once. `/unpinmsg` unpins the message the header shows.
- Discord: a video shows its first frame with ▶ instead of only its file name, and a click plays it in the chat. GIFs from Tenor and links to a video play as in Discord (a GIF by itself, in a loop) instead of showing a still picture.
- IRC: a line in another encoding than UTF-8 (Latin-1 or Windows-1252, from older clients) broke the connection; it now shows correctly.
- IRC: long messages were cut in the middle of a word, and a long `/me` arrived partly as plain text. They are now cut at a space into lines that fit, each part of an action an action.
- IRC: pasting many lines could get you thrown off the server for flooding. Lines now go out at a pace servers accept.
- IRC: the member list didn't follow mode changes (someone getting or losing @ or +), and didn't know the symbols of networks with other ones. Nicks with `[]\` and `{}|` were seen as different people where the server sees them as the same.
- IRC: kicks are always shown in the channel, with the reason, and parts and quits carry their reason.

### Changed

- Matrix: *Log in via the browser* (GitHub, Google, Apple, …) opens the homeserver's login page in a window of MultiZilla, which closes by itself once you are logged in, instead of in your own browser with a tab to close afterwards. Closing the window stops the login at once instead of after five minutes.
- On a phone (or a window narrower than 700 pixels) a message uses the whole width: the name and time stand above it instead of in two columns beside it, which left the text a strip of a third of the screen. The chat header is one line of facts with icon buttons, the status bar shows each network as a dot and its name (the state is in its tooltip), and the tab bar leaves out ← and →, as the phone has its own back button.
- On a phone, *Preferences* first shows its list of pages over the whole width; a tap opens a page, and ‹ *Preferences* or the phone's back button goes back to the list. On a page the label stands above its field, so neither is squeezed into a narrow column. *Networks & accounts* puts each account's buttons on a line of their own.
- Messages for you appear in one place: in a bar above the input line, where you are. An error is red and stays until you close it (✕); a message that something worked goes away by itself after a few seconds. An error no longer switches to the *MultiZilla* tab (it still keeps a copy of it), and the status bar now only shows the connections.
- A question (delete this message? open this link?) is now a small popup in the middle of the conversation, which dims behind it, instead of a bar above the input line that was easy to miss. *Enter* answers yes, *Esc* or a click beside it no.
- The log file (*Help › Open log file*) now also holds every line of the *MultiZilla* tab, so it contains everything MultiZilla told you.

## 0.6.0 (2026-12-11)

### Added

- Experimental, on Windows: MultiZilla can show its interface with the Servo web engine instead of WebView2 (*Preferences › General › Web engine*, then *Restart now*). Both engines are in every Windows build, which makes it bigger. Discord works in it too (tried briefly). It can't play video or sound itself yet: a click opens them in your own player. Drop-down lists open as a Windows menu. See `docs/servo.md`. *About* says which engine shows the interface: Servo, or WebView2 with its version.
- Experimental: Discord without its web app (*Preferences › Discord › Connect directly*), on by default. You log in through the Discord window as before; after that MultiZilla talks to Discord itself and the window closes, which saves half a gigabyte of memory and more. The window still opens for a captcha or a call. Discord may notice sooner that this isn't its own app: switch it off to go back to the web app.
- Themes: *Preferences › Themes* shows the colour schemes as small pictures in their own colours, and themes of your own: a folder with a `theme.json` in the `themes` folder (see `docs/themes.md`). `/theme <name>` switches from the input line.
- Feature plugins: besides chat networks, a plugin can add functionality, with `"type": "feature"` in its `plugin.json`. It can add commands to the input line (`/weather Ghent`), look at new messages on every network, show a line in a chat that only you see, and give notifications (see *Feature plugins* in `docs/plugins/README.md`). *Preferences › Plugins* lists networks and extra functionality apart.
- Muting a Matrix room (right-click it in the list, *Chat › Mute*, or `/mute`), for a while or forever. It is the same as *Mentions & keywords* in Element: a mention still comes through. A room muted in Element shows as muted here too.
- The *MultiZilla* tab shows the chats you use most at the top, on every network: a click opens one. Chats you opened or wrote in lately count more than those you used a lot long ago. Right-click one to take it out of the list; *Preferences › Appearance › Frequent chats in the MultiZilla tab* hides them.
- Back and forward buttons left of the tabs, as in a browser. Back and forward now also go through every step, as a browser does: after A, B, A, C, *Back* goes to A, then B, then A (before, each chat counted once). Right-click a button for the list of steps back or forward, to jump several at once.
- A **+** button in the member list adds people to a Telegram group or invites them to an IRC channel (names or @usernames, separated by commas). IRC now knows `/invite nick` too. People already in the group are skipped, and Telegram's refusals read as a sentence ("That person's privacy settings don't allow others to add them to groups.") instead of a code such as `USER_ALREADY_PARTICIPANT`.

### Changed

- Every plugin can be switched off in *Preferences › Plugins*, the built-in ones too (Telegram, Discord, IRC, Matrix): a switched-off plugin doesn't start with MultiZilla. Logging in to Telegram or Discord, or connecting to IRC, switches it on again.
- New defaults: the classic emesene smileys (*Preferences › Appearance › Emoticons*) and MultiZilla's own notification window in the corner (*Preferences › Notifications › Kind of notification*). If you never changed these settings, you now get the new defaults too; a setting you chose yourself stays as it is.
- The *View* menu is gone: everything in it is now on a page of its own, *Preferences › Appearance* (also *MultiZilla › Appearance…*), with the colours, text size and font that were under *General*. *People and groups apart* became *Chat list › People and groups: two lists, each with its own scroll bar, or one list*. The keys stay: Ctrl++, Ctrl+-, Ctrl+0 and Ctrl+Shift+A.
- Settings: each network and plugin has a settings file of its own, `plugin-data\<id>\config.json` in the settings folder (your IRC servers in `plugin-data\irc`, the Telegram accounts in `plugin-data\tg`, …); `config.json` keeps only MultiZilla's own settings. MultiZilla moves them there at the first start. An older version started afterwards doesn't find them.
- A pinned tab can be closed from its context menu (*Close tab*; also *Close {n} tabs* on a selection); *Close all*, *others* and *to the right* still keep pinned tabs open.

### Fixed

- The open chat counts as read as soon as you see its newest message: scrolled to the bottom and the window not minimized or in the tray. Before, a message only counted as read when MultiZilla had the focus, scrolling down to the bottom didn't count, and a chat could stay unread when the network counted the message just after MultiZilla had read it.
- Number fields (text size, port, minutes, …) have their own ▲▼ buttons and step with the arrow keys.
- Selected text has a colour of its own in each colour scheme.
- The text size (*Preferences*, Ctrl++ and Ctrl+-) now also changes the tabs, menus, chat list, status bar, chat header, member list and windows such as *Preferences*; before, it only changed the messages, the input line and the chat list.
- Copying selected messages (Ctrl+C) took along the read ticks (✓✓) and the markers *(edited)*, *(deleted)*, 📌 and ⏰, and a space or line break at the end; now only the text.
- The *new messages* line in a chat stayed until you closed it; now it goes a few seconds after the chat counts as read.
- Logging in to Telegram starts with the QR code: MultiZilla has its own API key built in, so you no longer create an app at my.telegram.org first. The API key is no longer in the settings: a key you entered yourself moves to the environment variables `MZ_TELEGRAM_API_ID` and `MZ_TELEGRAM_API_HASH` (Windows user variables) at the first start, and goes before the built-in one. A copy built without the key still asks for one, now with a link to my.telegram.org/apps and a note that the QR code comes next; before, it looked as if the QR login was gone.
- *Preferences › Plugins* lists every plugin, Telegram, Discord and IRC included (each network has been a plugin since 0.5.0); a click opens its page. Before, it only listed Matrix and plugins you added yourself.
- *Notify when online* (right-click a chat, or `/notify`) failed with an error as long as the list had never been changed, and so did the notification itself.

## 0.5.0 (2026-12-11)

### Added

- Formatting in Matrix and IRC: bold, italics, links, code, quotes, lists and spoilers in Matrix messages, and bold, italics, underline, strike and monospace from other IRC clients, show as such. What you type as `**bold**`, `__italic__`, `` `code` `` and the like is sent formatted on both.
- Demo mode (`multizilla --demo`) shows IRC and Matrix too: channels on Libera.Chat and OFTC with joins, parts, a topic and `/me` actions, a private IRC chat, a Matrix room and a Matrix direct chat.
- Matrix photos and stickers show in the conversation instead of as *[image] name.png*; videos, voice messages, audio and files open, play or save with a click. They download with your login, as homeservers require since Matrix 1.11. Plugins can send pictures and files too (`media` in a message, see `docs/plugins/README.md`).
- Plugins can send formatted messages (see `docs/plugins/README.md`, *Formatting*), and get what you typed both as text and with its formatting.
- Several Telegram accounts connected at the same time, instead of one at a time: their chats share the list, folders show per account, and each account has its own page in *Preferences* (profile, privacy, sessions, blocked people). The account switcher is gone; `/account` lists your accounts and opens the page of one. Commands for your own account (`/nick`, `/username`, `/photo`, `/add`, `/contact`) work on the account of the open chat.

### Changed

- The menu of a message (right-click, or ⋯ in the bar that shows when you point at it) starts with *Reply*, *Edit* and *Forward…*; *Delete* stays apart at the bottom.
- Groups with unread messages stand at the top of the groups in the chat list, right under the pinned ones, newest first, on every network: first those where you were mentioned, then the other unread groups that aren't muted. Muted groups only move up for a mention.

- The Telegram API key is read only from *Preferences › Networks & accounts › Telegram* (`config.json`); the separate file `telegram.config` is no longer used. If your key was only in that file, enter it once in Preferences.

- Discord is now a plugin program of its own (`multizilla-discord`), installed in the `plugins` folder next to MultiZilla. Nothing changes in how it works; your Discord login and pinned chats move to its own data folder (`plugin-data\dc`) at the first start.
- No more silent crashes: when MultiZilla crashes (a stack overflow, an error in TDLib, …) it starts again by itself, and says in its own tab what happened and when. After three crashes within ten minutes it stops trying. The details are in the log and in `crash-stderr.log` in the settings folder.
- IRC and Matrix are plugin programs of their own as well (`multizilla-irc`, `multizilla-matrix`), in the same `plugins` folder. Settings, servers and the Matrix login stay as they are. A crash in one of them no longer takes MultiZilla down.
- Telegram too: TDLib now runs in a plugin program of its own (`multizilla-telegram`, in `plugins\telegram`), one for all your Telegram accounts. Logins, API key, accounts and downloaded files stay where they were: nobody logs in again. An error in TDLib no longer takes MultiZilla down; Telegram starts again by itself.
- A plugin program of MultiZilla's own that stops unexpectedly (Telegram, Discord, IRC, Matrix) starts again by itself, at most three times in ten minutes; MultiZilla's tab says so each time.
- Plugins installed next to MultiZilla can open a web page in a window of their own, limited to the addresses in their `plugin.json`.
- On Windows, a hidden plugin window (such as Discord's) asks WebView2 to use less memory while it stays hidden; it keeps running and receiving messages.

### Fixed

- A Matrix group could open empty: its last 50 events were often all joins, leaves and reactions, and only messages are shown. MultiZilla now asks the server for messages only (with their senders' names), and reads further back when a page holds too few.
- A Matrix room whose last event was not a message (a reaction, an edit, someone joining) sank to the bottom of the chat list once read; it now keeps its place by when it was last active, and opening a chat also updates that from its newest message.
- Ending a Telegram session in a session that is less than a day old said only `FRESH_RESET_AUTHORISATION_FORBIDDEN`; it now explains that Telegram allows this only after 24 hours. Telegram's request to wait (`FLOOD_WAIT`) now says how many seconds.
- A Telegram message of a single emoji (such as 🥰) showed as *animated emoji*; it now shows the emoji itself, large. A dice throw (🎲, 🎯, 🏀 …) shows its emoji and the value thrown instead of *dice*.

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
