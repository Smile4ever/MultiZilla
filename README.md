# MultiZilla

Telegram-client in de stijl van ChatZilla, in Python met wxPython en Telethon.
Werkt op Windows, macOS en Linux.

## Installeren

Je hebt Python 3.10 of nieuwer nodig.

**Windows**

```
pip install -r requirements.txt
```

**macOS**

```
brew install portaudio libsndfile
pip3 install -r requirements.txt
```

**Linux (Debian/Ubuntu)**

```
sudo apt install libgtk-3-0 libwebkit2gtk-4.1-0 libnotify4 libportaudio2 libsndfile1 fonts-noto-color-emoji
pip install -f https://extras.wxpython.org/wxPython4/extras/linux/gtk3/ubuntu-24.04 wxPython
pip install -r requirements.txt
```

Op andere distributies installeer je dezelfde bibliotheken met je pakketbeheerder. Kies de wxPython-map die bij je distributie past, of laat pip wxPython zelf bouwen (dat duurt lang).

Je kan ook `pip install .` uitvoeren in deze map. Dan komt er een commando `multizilla` bij.

## Starten

- **Windows:** dubbelklik op `MultiZilla.pyw` om te starten zonder consolevenster.
- `python -m multizilla` start met een console, zodat je foutmeldingen ziet (gebruik `python3` op macOS en Linux).
- `python -m multizilla --demo` start de demo-modus met verzonnen chats, zonder account.
- Foutmeldingen komen ook in een logbestand. Je opent het via *Help › Logbestand openen*.
- De eerste keer helpt een instellingenwizard je de belangrijkste dingen te kiezen. Je opent hem later opnieuw via *MultiZilla › Instellingenwizard…*.

## Eerste keer inloggen

1. Maak op <https://my.telegram.org/apps> een app aan. Platform: Desktop; naam en korte naam kies je zelf.
2. Vul `api_id` en `api_hash` in het venster van MultiZilla in.
3. Vul je telefoonnummer in (bv. `+32470…`), dan de code die je in de Telegram-app krijgt, en zo nodig je wachtwoord voor tweestapsverificatie.

Je kan de sleutel ook in een bestand `telegram.config` zetten, in de map met instellingen:

```
api_id 1234567
api_hash 0123456789abcdef0123456789abcdef
```

**Deel je `api_hash` met niemand en zet hem nooit in een repository.** `.gitignore` sluit `telegram.config` al uit.

Waar MultiZilla zijn bestanden bewaart:

| Systeem | Instellingen, sessie en logbestand | Cache (afbeeldingen, bestanden) |
|---|---|---|
| Windows | `%APPDATA%\MultiZilla` | `%LOCALAPPDATA%\MultiZilla\cache` |
| macOS | `~/Library/Application Support/MultiZilla` | `~/Library/Caches/MultiZilla` |
| Linux | `~/.config/MultiZilla` | `~/.cache/MultiZilla` |

**Het bestand `telegram.session` geeft volledige toegang tot je account. Deel het met niemand en zet het niet in Dropbox.**
Met *Telegram › Uitloggen…* wordt de sessie ook aan de kant van Telegram ingetrokken.

## Wat het kan

- Layout van ChatZilla:
  - ledenlijst links, met rol (eigenaar, beheerder, bot) en online-status ("online" = nu online of in de laatste 60 seconden);
  - in de zijbalk staan echte vrienden bovenaan: mensen naar wie je de laatste 14 dagen minstens één bericht stuurde. De anderen staan eronder bij *Kennissen*. MultiZilla bepaalt dat bij het opstarten op de achtergrond en onthoudt het in `friends.json` (in de map met instellingen);
  - kopbalk met type, aantal leden, vastgezet bericht en beschrijving;
  - berichtenvenster met kolom voor tijd en naam, en markeringen `===`, `-->|` en `|<--`;
  - tabs onderaan met een pictogram, die kleuren bij activiteit en vermeldingen. Middelklik sluit een tab; wat dubbelklikken doet, kies je in *Voorkeuren*. Rechtsklik op een tab sluit ook alle tabs, de andere tabs of de tabs rechts ervan (alle tabs: Ctrl+Shift+W of `/closeall`). Rechtsklik › *Tab vastzetten* zet een tab compact vooraan, met een streepje eronder. Vastgezette tabs blijven staan als je door de andere tabs scrolt, gaan niet per ongeluk dicht en komen terug na een herstart;
  - half getypte berichten blijven per tab bewaard als je van tab wisselt. Een lijn *nieuwe berichten* toont waar je gebleven was;
  - invoerregel met `/commando's` en Tab-aanvulling van namen. Enter verstuurt, Shift+Enter begint een nieuwe regel. Spelfouten krijgen een rode golflijn; rechtsklik toont suggesties.
- Inline foto's, stickers en voorbeeldbeelden van video's, GIF's en videoberichten. Klik om ze groot te openen.
- Spraakberichten en audio met golfvorm, rechtstreeks afspelen en een miniplayer om te pauzeren en te spoelen.
- Antwoorden, reageren met emoji, bewerken, verwijderen, doorsturen, tekst of link kopiëren en bijlagen opslaan. Klik daarvoor op een tijdstempel of rechtsklik op een bericht.
- Berichten die iemand anders verwijdert, kan je lichtgrijs laten staan met "verwijderd" erachter (Voorkeuren). Standaard verdwijnen ze, zoals in Telegram.
- Bijlagen versturen via de knop *Bijlage…*, door bestanden te slepen of door een afbeelding of bestanden te plakken met Ctrl+V.
- Emoji, stickers en GIF's kiezen met de knop ☺ (Ctrl+E of `/sticker`, `/gif`): emoji gaan in je bericht, een sticker of bewaarde GIF wordt meteen verstuurd.
- Spraakberichten opnemen met *● Spraak* (Ctrl+R of `/record`): nog eens klikken verstuurt, Esc annuleert.
- Stil versturen (`/silent tekst`, zonder melding bij de ontvanger) en later versturen (`/schedule 18:30 tekst`, ook `+30m`, `morgen 9:00` of `24/12 18:00`). `/scheduled` toont de ingeplande berichten; je kan ze nu versturen of verwijderen.
- Peilingen: klik op een optie om te stemmen (bij meerdere antwoorden: aanvinken en dan *stemmen*). Rechtsklik › *Stem intrekken*. Een eigen peiling maak je met `/poll Vraag? | optie 1 | optie 2`; `-m` geeft meerdere antwoorden, `-o` maakt ze openbaar en een `*` voor een optie maakt er een quiz van.
- Knoppen onder botberichten: klik erop. Een link opent pas na bevestiging.
- Berichten vastzetten en losmaken (rechtsklik op een bericht, of `/pinmsg`). Het vastgezette bericht staat in de kopbalk; klik erop om erheen te springen.
- Locatie versturen met `/location 51.05, 3.72` of `/location adres` (het adres gaat na bevestiging naar OpenStreetMap), en een contactkaart met `/contact naam` (uit Google Contacten of je Telegram-vrienden).
- Chats dempen: rechtsklik › *Dempen* (1 uur, 8 uur, 2 dagen of altijd) of `/mute 8u`, `/unmute`. Gedempte chats staan als *gedempt* in de lijst.
- Zoeken in al je chats tegelijk: *Bewerken › Zoeken in alle chats…* (Ctrl+Shift+F) of `/search tekst`. Klik op een treffer om erheen te gaan.
- Chatmappen van Telegram: kies een map boven de zoekbalk in de zijbalk.
- Forumgroepen: klik op *onderwerpen* in de kopbalk (of `/topics`); een onderwerp opent in een eigen tabblad. Onder kanaalberichten staat *💬 reacties*: klik om de reacties te lezen en zelf te reageren.
- Groepen en kanalen aanmaken (*Telegram › Nieuwe groep…* of *Nieuw kanaal…*) en beheren: rechtsklik › *Beheer*, of IRC-commando's als `/invite`, `/kick`, `/ban`, `/unban`, `/op`, `/deop`, `/title`, `/topic` en `/link`.
- Lid worden van een kanaal of groep met `/join @naam` of een uitnodigingslink (t.me/+…); MultiZilla vraagt het eerst.
- Contact toevoegen met een telefoonnummer: *Telegram › Contact toevoegen…* of `/add +32470… Naam`.
- Mensen blokkeren en deblokkeren: rechtsklik op iemand › *Blokkeren…*, of `/block`, `/unblock`, `/blocked`.
- Je profiel bewerken: *Telegram › Profiel bewerken…* (naam, gebruikersnaam, bio en profielfoto), of `/bio`, `/username`, `/photo`.
- Privacy (wie je laatst gezien, profielfoto, telefoonnummer, … mag zien): *Telegram › Privacy…*. Uitzonderingen die je in de Telegram-app instelde, blijven staan.
- Actieve sessies bekijken en afmelden: *Telegram › Actieve sessies* of `/sessions`.
- Verhalen van je contacten en kanalen bekijken: *Telegram › Verhalen* of `/stories`.
- Concepten: een half getypt bericht staat ook in je andere Telegram-apps, en omgekeerd.
- Meerdere accounts: *Telegram › Account › Account toevoegen…*. Je wisselt via hetzelfde menu (of `/account naam`); er is telkens één account tegelijk verbonden. Elk account heeft een eigen sessiebestand (`telegram-naam.session`).
- Leesbevestigingen (✓ en ✓✓), "… typt", ongelezen-tellers, meldingen bij privéberichten en vermeldingen, en oudere berichten laden.
- Pictogram in het systeemvak met een rood bolletje en het aantal ongelezen berichten. Gedempte en gearchiveerde chats tellen niet mee. Klik erop om MultiZilla naar voren te halen. Rechtsklik toont: volgende ongelezen chat, meldingen aan of uit, en afsluiten. In *Voorkeuren* stel je in of minimaliseren of sluiten (X) MultiZilla naar het systeemvak stuurt.
- Kleur-emoji, de kleurenschema's Standaard, Donker en Licht, en instelbare tekstgrootte.
- Uit ChatZilla, via het menu *Beeld*:
  - *Lettertype*: Standaard, Schreef, Schreefloos of Vaste breedte;
  - *Tijdstempel*: datum en uur, alleen het uur, of het uur met seconden;
  - *Opeenvolgende berichten samenvouwen*: stuurt dezelfde persoon binnen 5 minuten meerdere berichten na elkaar, dan staat de naam er maar één keer (standaard aan);
  - *Vrienden en groepen rechts*: de zijbalk rechts in plaats van links.
- Trefwoorden, zoals de stalk words van ChatZilla: `/stalk woord` (of *Voorkeuren › Trefwoorden*). Een bericht met dat woord wordt gemarkeerd zoals een vermelding, de tab kleurt rood en je krijgt een melding. `/unstalk woord` haalt het weg, `/stalk` toont de lijst.
- Melden als iemand online komt, zoals `/notify` in ChatZilla: `/notify Anna` zet het aan of uit (ook via rechtsklik op een vriend). Je krijgt een melding en een regel in de Telegram-tab. `/notify` toont de lijst.
- Profielfoto's van vrienden en groepen in de zijbalk, in de kop van de chat en in meldingen. Zonder foto zie je, zoals in Telegram, initialen op een kleur.
- Archief: rechtsklik op een chat › *Archiveren* (of `/archive`). Gearchiveerde chats zitten onderaan de lijst achter *► Gearchiveerd (n)*; klik daarop, kies *Beeld › Gearchiveerde chats tonen* (Ctrl+Shift+A) of typ `/archived` om ze te tonen. Zoeken vindt ze altijd. Dit is Telegrams eigen archief, dus het geldt op al je toestellen.
- Emoticons in de stijl van emesene (*Beeld › Emoticons › emesene*): emoji en tekst-smileys zoals `:)` en `:D` worden emesene-emoticons; emoji zonder tegenhanger blijven systeem-emoji. Een bericht met alleen 1 tot 3 emoji wordt groot getoond.
- Zoeken in de hele geschiedenis van een chat (Ctrl+F), niet alleen in de geladen berichten. Een treffer aanklikken springt naar het bericht en laat het even oplichten.
- Een gesprek opslaan als tekstbestand (Ctrl+S of `/save`): de geladen berichten of de volledige geschiedenis, in de stijl van een ChatZilla-log.
- Chat openen met Ctrl+O (of Ctrl+J). Gearchiveerde chats tonen pas als je het vinkje *Ook gearchiveerde chats* aanzet.
- `/whois` toont ook de profielfoto. Commando's die MultiZilla niet kent (zoals `/mybots`) gaan in een bot- of groepschat gewoon naar Telegram; met `//` verstuur je altijd een tekst die met `/` begint.
- Meldingen worden per chat gebundeld ("3 nieuwe berichten in …") in plaats van een melding per bericht.
- Voor je een ontvangen bijlage opent die een programma of script kan zijn (`.exe`, `.bat`, `.js`, `.sh`, `.app`, …), vraagt MultiZilla eerst of je dat echt wil.

Typ `/help` in de app voor alle commando's en sneltoetsen.

## Taal

De interface is standaard in het Engels. Er is ook een Nederlandse vertaling.
Je kiest de taal in *MultiZilla › Voorkeuren…* of in de instellingenwizard. Met *Automatisch* volgt MultiZilla de taal van het systeem; zonder vertaling voor die taal blijft het Engels.
Na een taalwissel vraagt MultiZilla om opnieuw te starten. Eenmalig een andere taal: `python -m multizilla --lang nl`.

De vertalingen werken met GNU gettext. Ze staan in `multizilla/locale/<taal>/LC_MESSAGES/multizilla.po` en zijn te bewerken met elk PO-programma (Poedit, Weblate, Lokalize) of een teksteditor.

```
python tools/translations.py extract    # teksten uit de code -> multizilla/locale/multizilla.pot
python tools/translations.py update     # nieuwe teksten in elke .po zetten
python tools/translations.py compile    # .po -> .mo (wat het programma leest)
python tools/translations.py new de     # een nieuwe vertaling beginnen (hier: Duits)
```

Bij een nieuwe taal komt er ook een regel in `LANGUAGES` in `multizilla/i18n.py`. In de code is elke zichtbare tekst Engels en staat ze in `_("...")`, of in `ngettext(...)` als er een aantal in zit. De regels staan bovenaan `i18n.py`.
De standaardknoppen van het systeem (zoals OK en Annuleren in sommige dialoogvensters) volgen de taal van het systeem.

## Spellingscontrole

MultiZilla gebruikt de spellingscontrole van Windows, volledig lokaal: er gaat niets naar het internet.
In *MultiZilla › Voorkeuren…* kies je de talen. Standaard is dat de taal van Windows.
Per bericht neemt MultiZilla automatisch de taal met de minste fouten.
De lijst toont alleen talen waarvoor Windows een woordenboek heeft.
Een taal toevoegen doe je in *Instellingen › Tijd en taal › Taal en regio*: voeg de taal toe met het onderdeel voor spellingscontrole.

Op macOS en Linux doet het invoerveld zelf de spellingscontrole, met de talen van het systeem (op Linux via GTK en de woordenboeken van hunspell/enchant). Een taalkeuze per bericht is daar niet mogelijk.

## Google Contacten en vriendenkaart

1. Ga naar <https://contacts.google.com>, kies *Exporteren* en dan *Google CSV* of *vCard*.
2. Kies in MultiZilla *Contacten › Google Contacten importeren…* en open het bestand.

MultiZilla koppelt contacten aan je Telegram-vrienden. Dat gebeurt op telefoonnummer, of anders op naam als die naam maar één keer voorkomt.
Bij een gekoppelde vriend toont de kopbalk het adres, de verjaardag, het werk en het e-mailadres. Klik op het adres om het op de kaart te zien.

*Contacten › Vriendenkaart* (Ctrl+Shift+K) toont alle contacten met een adres op een OpenStreetMap-kaart:

- blauw: Telegram-vrienden;
- grijs: andere contacten.

Klik op een punt voor de gegevens en de link *Chat openen*.

Om adressen op de kaart te zetten, stuurt MultiZilla ze één keer naar Nominatim van OpenStreetMap, met hoogstens één adres per seconde. Het resultaat wordt bewaard in `geocache.json`.
De contacten zelf staan in `contacts.json`. Beide bestanden staan in de map met instellingen en dus niet in Dropbox. *Geïmporteerde contacten wissen…* verwijdert de contacten weer.
Opnieuw importeren werkt de contacten bij.

## Bekende beperkingen

- Samengestelde emoji (gezinnen, huidskleuren, vlaggen) tonen alleen het eerste teken.
- Geanimeerde stickers en video's spelen niet inline. Je ziet een stilstaand beeld met ▶, en een klik opent ze in de standaardspeler.
- Nog niet ingebouwd: geheime chats en bellen (ook videobellen en groepsgesprekken).
- Meerdere accounts zijn er één tegelijk: wisselen verbreekt de verbinding met het vorige account.
- Chatmappen kan je kiezen, maar niet aanmaken of wijzigen; dat doe je in de Telegram-app.
- De interface is alleen in het Nederlands.
- macOS en Linux zijn alleen automatisch getest (zie *Bouwen en testen*), nog niet met de hand.

## Bouwen en testen

Tests draaien:

```
python -m unittest discover -s tests -t . -v
python tools/translations.py check     # vertalingen actueel (gebeurt ook in CI)
```

Een los programma bouwen (map `dist/`) met PyInstaller, op het systeem waarvoor je bouwt:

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

Dat geeft `dist\MultiZilla-0.3-setup.exe`. Het installeert per gebruiker, zonder beheerdersrechten, in `%LOCALAPPDATA%\Programs\MultiZilla`, met een snelkoppeling in het Startmenu en een vermelding bij *Apps* om te verwijderen. Bij het verwijderen kan je kiezen of je instellingen en aanmelding ook weg moeten.
Zonder codesigning-certificaat toont Windows SmartScreen de eerste keer "Onbekende uitgever" (*Meer info › Toch uitvoeren*).

**macOS (DMG).** Op een Mac, na PyInstaller:

```
sh packaging/macos/make_dmg.sh
```

Dat geeft `dist/MultiZilla-0.3-macOS.dmg`. Zonder ondertekening blokkeert macOS de app de eerste keer. De gebruiker opent ze dan via *Systeeminstellingen › Privacy en beveiliging › Toch openen*.
Om dat te vermijden heb je een Apple Developer-account nodig (99 dollar per jaar). Met een "Developer ID Application"-certificaat en een profiel van `xcrun notarytool store-credentials` zet je `MACOS_SIGN_IDENTITY` en `MACOS_NOTARY_PROFILE`; het script ondertekent en notariseert dan zelf.
Een pakket werkt alleen op het type Mac waarop het gebouwd is (Apple Silicon of Intel).

**Linux (Flatpak).** Met `flatpak-builder`:

```
flatpak install flathub org.gnome.Platform//50 org.gnome.Sdk//50
flatpak-builder --user --install --force-clean build-flatpak packaging/flatpak/org.itsafeature.MultiZilla.yml
flatpak run org.itsafeature.MultiZilla
```

De eerste keer duurt dat lang, omdat wxPython gecompileerd wordt. In de Flatpak staan instellingen in `~/.var/app/org.itsafeature.MultiZilla/config/MultiZilla`. MultiZilla mag er alleen in de mappen Downloads, Documenten, Afbeeldingen, Video's en Muziek.
Voor Flathub zelf moet het manifest nog aangepast: daar mag het bouwen geen internet gebruiken, dus alle Python-pakketten moeten als bron in het manifest staan (met `flatpak-pip-generator`).

`.github/workflows/ci.yml` draait de tests en bouwt bij elke push naar GitHub de setup.exe, de .dmg, een .tar.gz voor Linux en de .flatpak. Je vindt ze bij de run onder *Artifacts*.

## Opbouw

| Bestand | Inhoud |
|---|---|
| `multizilla/ui.py` | hoofdvenster: opbouw, menu's, voorkeuren, afsluiten, `main()` |
| `multizilla/widgets.py` | berichtenvenster, zweefbalk, tabbalk, chatlijsten |
| `multizilla/frame_*.py` | de rest van het hoofdvenster, per onderwerp: `backend` (gebeurtenissen), `tabs`, `look` (schema's, tekenen), `sidebar`, `input`, `messages`, `media`, `search` (zoeken, opslaan), `notify` (meldingen, systeemvak), `contacts` (kaart), `commands` |
| `multizilla/render.py` | HTML voor berichtenvenster en kopbalk, kleurenschema's |
| `multizilla/backend_tg.py` | Telegram via Telethon, in een eigen asyncio-thread |
| `multizilla/backend_tg_more.py` | extra Telegram-functies: dempen, peilingen, groepen, privacy, stickers, draden, verhalen |
| `multizilla/frame_more.py`, `frame_groups.py`, `frame_extras.py` | de interface daarvan (commando's, menu's, draad-tabbladen, opnemen, chatmappen, accounts) |
| `multizilla/frame_watch.py` | trefwoorden (`/stalk`) en melden als iemand online komt (`/notify`) |
| `multizilla/cmdparse.py` | argumenten van commando's ontleden (tijdstippen, peilingen, coördinaten) |
| `multizilla/backend_demo.py` | offline demo met dezelfde interface |
| `multizilla/mediautil.py` | miniaturen, golfvormen, emoji, audiospeler |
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
| `tests/` | tests |
| `packaging/` | PyInstaller-recept, Linux-menu-item, macOS-icoon; `windows/` (NSIS), `macos/` (DMG, ondertekening), `flatpak/` |

## Licentie

MultiZilla valt onder de GNU GPL v3 of later (zie `COPYING`). De emoticons in `multizilla/themes/emesene` komen uit [emesene](https://github.com/emesene/emesene) en vallen onder dezelfde licentie.
Leaflet (`multizilla/web/leaflet`) valt onder de BSD-2-licentie (zie het `LICENSE`-bestand in die map). De kaartgegevens zijn © OpenStreetMap-bijdragers.
