# MultiZilla ontwikkelen

Voor wie aan MultiZilla zelf werkt: tests, vertalingen, screenshots, pakketten bouwen en de opbouw van de code.
Installeren en gebruiken staat in de [README](../README.md).

## Starten vanuit de broncode

```
pip install -r requirements.txt
python -m multizilla              # met console: je ziet de foutmeldingen
python -m multizilla --demo       # verzonnen chats, zonder account of verbinding
python -m multizilla --lang en    # eenmalig een andere taal
```

De demo gebruikt eigen mappen (de app heet dan `MultiZilla-demo`) en bewaart geen instellingen. Ze raakt je echte account en instellingen dus niet.

Op Windows heeft het berichtenvenster de Edge WebView2-runtime nodig. Die zit standaard in Windows 10 en 11. Start je Python via het startprogramma van de Python Install Manager (`bin\python.exe`), dan zoekt `webout.setup_webview_env()` zelf `WebView2Loader.dll` op.

## Tests

```
python -m unittest discover -s tests -t . -v
python tools/translations.py check     # vertalingen actueel (gebeurt ook in CI)
```

De tests in `tests/` testen de delen zonder venster: commando's ontleden, exporteren, mediagroottes, de videostream, enzovoort.

## Vertalingen

De vertalingen werken met GNU gettext. Ze staan in `multizilla/locale/<taal>/LC_MESSAGES/multizilla.po` en zijn te bewerken met elk PO-programma (Poedit, Weblate, Lokalize) of een teksteditor.

```
python tools/translations.py extract    # teksten uit de code -> multizilla/locale/multizilla.pot
python tools/translations.py update     # nieuwe teksten in elke .po zetten
python tools/translations.py compile    # .po -> .mo (wat het programma leest)
python tools/translations.py new de     # een nieuwe vertaling beginnen (hier: Duits)
```

Bij een nieuwe taal komt er ook een regel in `LANGUAGES` in `multizilla/i18n.py`. Is de taal niet bekend in `_REGION` in hetzelfde bestand, voeg ze daar dan ook toe: zo krijgen de standaardvensters van Windows dezelfde taal.

In de code is elke zichtbare tekst Engels en staat ze in `_("...")`, of in `ngettext(...)` als er een aantal in zit. De regels staan bovenaan `i18n.py`. Commit ook het gecompileerde `.mo`-bestand.

## Screenshots

De afbeeldingen in `docs/screenshots/` komen uit de demo, dus met verzonnen chats:

```
python tools/screenshots.py                 # alle scènes, Engelse interface
python tools/screenshots.py chat viewer     # alleen deze scènes
python tools/screenshots.py --lang nl       # Nederlandse interface
```

Elke scène draait in een eigen MultiZilla-proces. De vensters verschijnen even op het scherm. Laat de muis met rust tijdens de scène `hover`: die beweegt de muis zelf. Voor `map` is internet nodig voor de kaarttegels.
Ook de standaardvensters van Windows (Ja/Nee, bestand openen) volgen de gekozen taal; zie `i18n._system_dialogs`.
Nieuwe scènes voeg je toe in `SCENES` in `tools/screenshots.py`. Een dialoogvenster staat in `DIALOGS`; daarvan wordt alleen het venster zelf vastgelegd.

## Een los programma bouwen

Bouw met PyInstaller (resultaat in de map `dist/`), op het systeem waarvoor je bouwt:

```
pip install pyinstaller
pyinstaller --noconfirm packaging/multizilla.spec
```

Op macOS geeft dat `MultiZilla.app`. Op Linux kan je `packaging/multizilla.desktop` in `~/.local/share/applications` zetten voor een menu-item.
Het pakket bevat geen sleutels of sessies: die staan altijd in de map met instellingen van de gebruiker.

### Installatiepakketten

**Windows (NSIS).** Installeer [NSIS](https://nsis.sourceforge.io) en voer na PyInstaller uit:

```
makensis /DVERSION=0.3 packaging\windows\multizilla.nsi
```

Dat geeft `dist\MultiZilla-0.3-setup.exe`.
- Het installeert per gebruiker, zonder beheerdersrechten, in `%LOCALAPPDATA%\Programs\MultiZilla`.
- Er komt een snelkoppeling in het Startmenu en een vermelding bij *Apps* om te verwijderen.
- Bij het verwijderen kan je kiezen of je instellingen en aanmelding ook weg moeten.

Zonder codesigning-certificaat toont Windows SmartScreen de eerste keer "Onbekende uitgever" (*Meer info › Toch uitvoeren*).

**macOS (DMG).** Op een Mac, na PyInstaller:

```
sh packaging/macos/make_dmg.sh
```

Dat geeft `dist/MultiZilla-0.3-macOS.dmg`. Zonder ondertekening blokkeert macOS de app de eerste keer. De gebruiker opent ze dan via *Systeeminstellingen › Privacy en beveiliging › Toch openen*.

Ondertekenen kan alleen met een Apple Developer-account (99 dollar per jaar):
1. Maak een "Developer ID Application"-certificaat.
2. Maak een profiel met `xcrun notarytool store-credentials`.
3. Zet `MACOS_SIGN_IDENTITY` en `MACOS_NOTARY_PROFILE`. Het script ondertekent en notariseert dan zelf.

Een pakket werkt alleen op het type Mac waarop het gebouwd is (Apple Silicon of Intel).

**Linux (Flatpak).** Met `flatpak-builder`:

```
flatpak install flathub org.gnome.Platform//50 org.gnome.Sdk//50
flatpak-builder --user --install --force-clean build-flatpak packaging/flatpak/org.itsafeature.MultiZilla.yml
flatpak run org.itsafeature.MultiZilla
```

De eerste keer duurt dat lang, omdat wxPython gecompileerd wordt.
In de Flatpak staan de instellingen in `~/.var/app/org.itsafeature.MultiZilla/config/MultiZilla`. MultiZilla mag er alleen in de mappen Downloads, Documenten, Afbeeldingen, Video's en Muziek.

Voor Flathub zelf moet het manifest nog aangepast worden. Daar mag het bouwen geen internet gebruiken, dus alle Python-pakketten moeten als bron in het manifest staan (met `flatpak-pip-generator`).

### CI

`.github/workflows/ci.yml` draait bij elke push naar GitHub de tests en bouwt:
- de setup.exe;
- de .dmg;
- een .tar.gz voor Linux;
- de .flatpak.

Je vindt ze bij de run onder *Artifacts*.

## Opbouw

| Bestand | Inhoud |
|---|---|
| `multizilla/ui.py` | hoofdvenster: opbouw, menu's, voorkeuren, afsluiten, `main()` |
| `multizilla/frame_*.py` | de rest van het hoofdvenster, per onderwerp: `backend` (gebeurtenissen), `tabs`, `look` (schema's, tekenen), `sidebar`, `input`, `messages`, `media`, `search` (zoeken, opslaan), `notify` (meldingen, systeemvak), `contacts` (kaart), `commands` |
| `multizilla/webout.py` | het berichtenvenster en de kopbalk: één webpagina in een WebView (Edge WebView2 op Windows), met de zweefbalk; zet ook de web-engine klaar (`setup_webview_env`) |
| `multizilla/render.py` | HTML voor berichtenvenster, kopbalk en gedeelde media; kleurenschema's |
| `multizilla/viewer.py` | viewer voor foto's, video's en PDF's, met voortgang tijdens het downloaden |
| `multizilla/streamer.py` | lokale HTTP-server die een video al laat spelen terwijl hij nog downloadt |
| `multizilla/mapview.py` | vriendenkaart (Leaflet en OpenStreetMap in een WebView) |
| `multizilla/widgets.py` | tabbalk, chatlijsten en andere delen van het hoofdvenster |
| `multizilla/splitter.py`, `tray.py` | scheidingsbalk tussen de panelen, pictogram in het systeemvak |
| `multizilla/backend_tg.py` | Telegram via Telethon, in een eigen asyncio-thread |
| `multizilla/backend_tg_more.py` | extra Telegram-functies: dempen, peilingen, groepen, privacy, stickers, draden, verhalen |
| `multizilla/frame_more.py`, `frame_groups.py`, `frame_extras.py` | de interface daarvan (commando's, menu's, draad-tabbladen, opnemen, chatmappen, accounts) |
| `multizilla/frame_watch.py` | trefwoorden (`/stalk`) en melden als iemand online komt (`/notify`) |
| `multizilla/cmdparse.py` | argumenten van commando's ontleden (tijdstippen, peilingen, coördinaten) |
| `multizilla/backend_demo.py` | offline demo met dezelfde interface als `backend_tg` |
| `multizilla/mediautil.py` | miniaturen, mediagroottes, golfvormen, emoji, audiospeler |
| `multizilla/avatars.py` | ronde profielfoto's en initialen (zijbalk, kop, meldingen) |
| `multizilla/model.py`, `config.py`, `dialogs.py`, `dialogs_more.py` | datamodel, instellingen, dialoogvensters |
| `multizilla/wizard.py` | instellingenwizard |
| `multizilla/export.py` | gesprek als tekstbestand |
| `multizilla/osutil.py` | verschillen tussen Windows, macOS en Linux (mappen, lettertypen, bestanden openen) |
| `multizilla/inputctrl.py`, `spellcheck.py` | invoerveld en spellingscontrole voor Windows |
| `multizilla/inputctrl_portable.py`, `spelling.py` | invoerveld voor macOS en Linux, spellingscontrole per systeem |
| `multizilla/applog.py` | logbestand en foutafhandeling |
| `multizilla/i18n.py`, `multizilla/locale/` | taalkeuze en vertalingen (gettext) |
| `tools/translations.py` | vertalingen bijwerken en compileren |
| `tools/screenshots.py` | screenshots voor de documentatie |
| `tests/` | tests |
| `packaging/` | PyInstaller-recept, Linux-menu-item, macOS-icoon; `windows/` (NSIS), `macos/` (DMG, ondertekening), `flatpak/` |

Een paar dingen die je niet meteen uit de code haalt:

- **Berichtenvenster.** De pagina is een vaste HTML/JS-schil. Python geeft nieuwe inhoud door met `setContent(...)` en de pagina stuurt gebeurtenissen terug via `window.mz.postMessage`.
  Een waakhond maakt de WebView opnieuw aan als de pagina niet meer antwoordt, en zet je dan terug op dezelfde plaats.
- **Web-engine.** Elk proces krijgt een eigen gegevensmap voor de web-engine (`%LOCALAPPDATA%\MultiZilla\webview\<pid>`). Zo zitten twee MultiZilla's, of de demo en een test, elkaar niet in de weg.
- **Afbeeldingen.** Ze worden op schermpixels gemaakt en in CSS-pixels getoond, zodat ze scherp zijn op schermen met hoge DPI.
- **Backend en interface.** De backend draait in een eigen thread. Naar de interface gaat alles via `wx.CallAfter` (`_ui(...)` in `backend_tg.py`).
