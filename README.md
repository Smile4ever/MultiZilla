# MultiZilla

Een Telegram-programma voor je computer, in de stijl van de klassieke chatclient ChatZilla: tabs onderaan, een zijbalk met vrienden en groepen, en een berichtenvenster met tijd en naam in kolommen.
Werkt op Windows, macOS en Linux.

![Een groepschat in MultiZilla](docs/screenshots/chat.png)

Wil je aan MultiZilla zelf werken (tests, vertalingen, pakketten bouwen)? Zie [docs/development.md](docs/development.md).

## Installeren

Je hebt Python 3.10 of nieuwer nodig.

**Windows**

```
pip install -r requirements.txt
```

Windows 10 en 11 hebben de Edge WebView2-runtime al aan boord. MultiZilla gebruikt die voor het berichtenvenster en de viewer.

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
- `python -m multizilla --demo` start de demo-modus met verzonnen chats, zonder account. Zo kan je alles eens proberen.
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

### Het venster

- **Zijbalk.**
  - Echte vrienden staan bovenaan: mensen naar wie je de laatste 14 dagen minstens één bericht stuurde. De anderen staan eronder bij *Kennissen*. MultiZilla bepaalt dat bij het opstarten op de achtergrond en onthoudt het in `friends.json` (in de map met instellingen).
  - Je ziet ook de profielfoto's, of zoals in Telegram initialen op een kleur.
  - In groepen staat de ledenlijst met rol (eigenaar, beheerder, bot) en online-status ("online" = nu online of in de laatste 60 seconden).
- **Kopbalk.** Bovenaan de chat staan:
  - de profielfoto, de naam en het soort chat;
  - de belangrijkste gegevens (leden, online, beheerders, link);
  - knoppen zoals *Gedeelde media*;
  - het vastgezette bericht (klik om erheen te springen) en de beschrijving (klik om alles te lezen).
- **Berichtenvenster.**
  - Een kolom voor tijd en naam, en markeringen `===`, `-->|` en `|<--` zoals in ChatZilla.
  - Een lijn *nieuwe berichten* toont waar je gebleven was.
- **Tabs onderaan**, met een pictogram. Ze kleuren bij activiteit en vermeldingen.
  - Middelklik sluit een tab; wat dubbelklikken doet, kies je in *Voorkeuren*.
  - Rechtsklik op een tab sluit ook alle tabs, de andere tabs of de tabs rechts ervan (alle tabs: Ctrl+Shift+W of `/closeall`).
  - Rechtsklik › *Tab vastzetten* zet een tab compact vooraan, met een streepje eronder. Vastgezette tabs blijven staan als je door de andere tabs scrolt, gaan niet per ongeluk dicht en komen terug na een herstart.
  - Half getypte berichten blijven per tab bewaard als je van tab wisselt.
- **Invoerregel.**
  - `/commando's` en Tab-aanvulling van namen.
  - Enter verstuurt, Shift+Enter begint een nieuwe regel.
  - Spelfouten krijgen een rode golflijn; rechtsklik toont suggesties.
- **Kleurenschema's** Standaard, Donker en Licht, en een instelbare tekstgrootte.

![Het donkere kleurenschema](docs/screenshots/dark.png)

- Uit ChatZilla, via het menu *Beeld*:
  - *Lettertype*: Standaard, Schreef, Schreefloos of Vaste breedte;
  - *Tijdstempel*: datum en uur, alleen het uur, of het uur met seconden;
  - *Opeenvolgende berichten samenvouwen*: stuurt dezelfde persoon binnen 5 minuten meerdere berichten na elkaar, dan staat de naam er maar één keer (standaard aan);
  - *Vrienden en groepen rechts*: de zijbalk rechts in plaats van links.

### Berichten

Wijs een bericht aan en er verschijnt een balk met snelle reacties, *Antwoorden* en een menu met de rest.

![De balk bij een bericht](docs/screenshots/hover.png)

- Antwoorden, reageren met emoji, bewerken, verwijderen, doorsturen, tekst of link kopiëren en bijlagen opslaan. Dat kan ook via een klik op het tijdstip of rechtsklik op een bericht.
- Berichten die iemand anders verwijdert, kan je lichtgrijs laten staan met "verwijderd" erachter (Voorkeuren). Standaard verdwijnen ze, zoals in Telegram.
- Stil versturen (`/silent tekst`, zonder melding bij de ontvanger) en later versturen (`/schedule 18:30 tekst`, ook `+30m`, `morgen 9:00` of `24/12 18:00`). `/scheduled` toont de ingeplande berichten; je kan ze nu versturen of verwijderen.
- Peilingen.
  - Stemmen: klik op een optie (bij meerdere antwoorden: aanvinken en dan *stemmen*). Rechtsklik › *Stem intrekken*.
  - Een eigen peiling maak je met `/poll Vraag? | optie 1 | optie 2`. `-m` geeft meerdere antwoorden, `-o` maakt ze openbaar en een `*` voor een optie maakt er een quiz van.
- Knoppen onder botberichten: klik erop. Een link opent pas na bevestiging.
- Berichten vastzetten en losmaken (rechtsklik op een bericht, of `/pinmsg`).
- Locatie versturen met `/location 51.05, 3.72` of `/location adres` (het adres gaat na bevestiging naar OpenStreetMap), en een contactkaart met `/contact naam` (uit Google Contacten of je Telegram-vrienden).
- Leesbevestigingen (✓ en ✓✓), "… typt", ongelezen-tellers en oudere berichten laden door naar boven te scrollen.
- Concepten: een half getypt bericht staat ook in je andere Telegram-apps, en omgekeerd.
- Emoticons in de stijl van emesene (*Beeld › Emoticons › emesene*). Emoji en tekst-smileys zoals `:)` en `:D` worden emesene-emoticons; emoji zonder tegenhanger blijven systeem-emoji. Een bericht met alleen 1 tot 3 emoji wordt groot getoond.

![Een privégesprek met een spraakbericht](docs/screenshots/private.png)

### Foto's, video's en bestanden

- Foto's, stickers en voorbeeldbeelden van video's, GIF's en videoberichten staan groot in het gesprek. Een fotoalbum staat netjes in rijen.
- Klik op een foto, video of PDF om hem te openen in de viewer.
  - Met ← en → (of ◀ ▶) blader je door alle foto's en video's van de chat. Esc sluit.
  - Een video speelt al terwijl hij nog downloadt. Bij andere bestanden zie je hoe ver de download is, met snelheid en resterende tijd.
  - *Extern* opent het bestand in je eigen programma, *Opslaan…* bewaart het.

![Een foto in de viewer](docs/screenshots/viewer.png)

- *Gedeelde media* in de kopbalk toont alle foto's en video's, bestanden, links, muziek en spraakberichten van een chat. Kom je terug uit de viewer, dan sta je nog op dezelfde plek.

![Gedeelde media van een groep](docs/screenshots/shared.png)

- Spraakberichten en audio met golfvorm, rechtstreeks afspelen, en een miniplayer om te pauzeren en te spoelen.
- Spraakberichten opnemen met *● Spraak* (Ctrl+R of `/record`): nog eens klikken verstuurt, Esc annuleert.
- Bijlagen versturen via de knop *Bijlage…*, door bestanden te slepen, of door een afbeelding of bestanden te plakken met Ctrl+V.
- Emoji, stickers en GIF's kiezen met de knop ☺ (Ctrl+E of `/sticker`, `/gif`). Emoji gaan in je bericht; een sticker of bewaarde GIF wordt meteen verstuurd.

![Emoji, stickers en GIF's kiezen](docs/screenshots/picker.png)

- Voor je een ontvangen bijlage opent die een programma of script kan zijn (`.exe`, `.bat`, `.js`, `.sh`, `.app`, …), vraagt MultiZilla eerst of je dat echt wil.

### Chats vinden en ordenen

- Chat openen met Ctrl+O (of Ctrl+J). Gearchiveerde chats tonen pas als je het vinkje *Ook gearchiveerde chats* aanzet.

![Een chat openen met Ctrl+O](docs/screenshots/open.png)

- Zoeken:
  - in al je chats tegelijk: *Bewerken › Zoeken in alle chats…* (Ctrl+Shift+F) of `/search tekst`. Klik op een treffer om erheen te gaan;
  - in de hele geschiedenis van één chat (Ctrl+F), niet alleen in de geladen berichten. Een treffer aanklikken springt naar het bericht en laat het even oplichten.
- Chatmappen van Telegram: kies een map boven de zoekbalk in de zijbalk.
- Archief: rechtsklik op een chat › *Archiveren* (of `/archive`).
  - Gearchiveerde chats zitten onderaan de lijst achter *► Gearchiveerd (n)*.
  - Je toont ze met een klik daarop, met *Beeld › Gearchiveerde chats tonen* (Ctrl+Shift+A) of met `/archived`. Zoeken vindt ze altijd.
  - Dit is Telegrams eigen archief, dus het geldt op al je toestellen.
- Chats dempen: rechtsklik › *Dempen* (1 uur, 8 uur, 2 dagen of altijd), of `/mute 8u` en `/unmute`. Gedempte chats staan als *gedempt* in de lijst.
- Forumgroepen: klik op *onderwerpen* in de kopbalk (of `/topics`); een onderwerp opent in een eigen tabblad. Onder kanaalberichten staat *💬 reacties*: klik om de reacties te lezen en zelf te reageren.
- Een gesprek opslaan als tekstbestand (Ctrl+S of `/save`): de geladen berichten of de volledige geschiedenis, in de stijl van een ChatZilla-log.

### Meldingen

- Meldingen bij privéberichten en vermeldingen, per chat gebundeld ("3 nieuwe berichten in …").
- Pictogram in het systeemvak met een rood bolletje en het aantal ongelezen berichten. Gedempte en gearchiveerde chats tellen niet mee.
  - Klik erop om MultiZilla naar voren te halen.
  - Rechtsklik toont: volgende ongelezen chat, meldingen aan of uit, en afsluiten.
  - In *Voorkeuren* stel je in of minimaliseren of sluiten (X) MultiZilla naar het systeemvak stuurt.
- Trefwoorden, zoals de stalk words van ChatZilla: `/stalk woord` (of *Voorkeuren › Trefwoorden*).
  - Een bericht met dat woord wordt gemarkeerd zoals een vermelding, de tab kleurt rood en je krijgt een melding.
  - `/unstalk woord` haalt het weg, `/stalk` toont de lijst.
- Melden als iemand online komt, zoals `/notify` in ChatZilla.
  - `/notify Anna` zet het aan of uit (ook via rechtsklik op een vriend).
  - Je krijgt een melding en een regel in de Telegram-tab. `/notify` toont de lijst.

### Groepen, contacten en je account

- Groepen en kanalen aanmaken (*Telegram › Nieuwe groep…* of *Nieuw kanaal…*) en beheren: rechtsklik › *Beheer*, of IRC-commando's als `/invite`, `/kick`, `/ban`, `/unban`, `/op`, `/deop`, `/title`, `/topic` en `/link`.
- Lid worden van een kanaal of groep met `/join @naam` of een uitnodigingslink (t.me/+…); MultiZilla vraagt het eerst.
- Contact toevoegen met een telefoonnummer: *Telegram › Contact toevoegen…* of `/add +32470… Naam`.
- Mensen blokkeren en deblokkeren: rechtsklik op iemand › *Blokkeren…*, of `/block`, `/unblock`, `/blocked`.
- Je profiel bewerken: *Telegram › Profiel bewerken…* (naam, gebruikersnaam, bio en profielfoto), of `/bio`, `/username`, `/photo`.
- Privacy (wie je laatst gezien, profielfoto, telefoonnummer, … mag zien): *Telegram › Privacy…*. Uitzonderingen die je in de Telegram-app instelde, blijven staan.
- Actieve sessies bekijken en afmelden: *Telegram › Actieve sessies* of `/sessions`.
- Verhalen van je contacten en kanalen bekijken: *Telegram › Verhalen* of `/stories`.
- Meerdere accounts: *Telegram › Account › Account toevoegen…*. Je wisselt via hetzelfde menu (of `/account naam`); er is telkens één account tegelijk verbonden. Elk account heeft een eigen sessiebestand (`telegram-naam.session`).
- `/whois` toont ook de profielfoto. Commando's die MultiZilla niet kent (zoals `/mybots`) gaan in een bot- of groepschat gewoon naar Telegram. Met `//` verstuur je altijd een tekst die met `/` begint.

Typ `/help` in de app voor alle commando's en sneltoetsen.

## Voorkeuren en taal

Alles instellen doe je in *MultiZilla › Voorkeuren…*:

![Voorkeuren](docs/screenshots/prefs.png)

De interface is standaard in het Engels. Er is ook een Nederlandse vertaling.
Je kiest de taal in de voorkeuren of in de instellingenwizard. Met *Automatisch* volgt MultiZilla de taal van het systeem; zonder vertaling voor die taal blijft het Engels.
Op Windows krijgen ook de standaardvensters (Ja/Nee, bestand openen en opslaan) de taal van MultiZilla, als Windows die taal kent.
Na een taalwissel vraagt MultiZilla om opnieuw te starten. Eenmalig een andere taal: `python -m multizilla --lang nl`.

Wil je MultiZilla vertalen? Zie *Vertalingen* in [docs/development.md](docs/development.md#vertalingen).

## Spellingscontrole

MultiZilla gebruikt de spellingscontrole van Windows, volledig lokaal: er gaat niets naar het internet.
- In *Voorkeuren* kies je de talen. Standaard is dat de taal van Windows.
- Per bericht neemt MultiZilla automatisch de taal met de minste fouten.
- De lijst toont alleen talen waarvoor Windows een woordenboek heeft.
- Een taal toevoegen doe je in *Instellingen › Tijd en taal › Taal en regio*: voeg de taal toe met het onderdeel voor spellingscontrole.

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

![De vriendenkaart](docs/screenshots/map.png)

Om adressen op de kaart te zetten, stuurt MultiZilla ze één keer naar Nominatim van OpenStreetMap, met hoogstens één adres per seconde. Het resultaat wordt bewaard in `geocache.json`.
De contacten zelf staan in `contacts.json`. Beide bestanden staan in de map met instellingen, dus niet in Dropbox.
Opnieuw importeren werkt de contacten bij. *Geïmporteerde contacten wissen…* verwijdert ze weer.

## Bekende beperkingen

- Samengestelde emoji (gezinnen, huidskleuren, vlaggen) tonen alleen het eerste teken.
- Video's, GIF's en geanimeerde stickers spelen niet in het gesprek zelf: je ziet een stilstaand beeld met ▶, en een klik opent ze in de viewer.
- Nog niet ingebouwd: geheime chats en bellen (ook videobellen en groepsgesprekken).
- Meerdere accounts zijn er één tegelijk: wisselen verbreekt de verbinding met het vorige account.
- Chatmappen kan je kiezen, maar niet aanmaken of wijzigen; dat doe je in de Telegram-app.
- macOS en Linux zijn alleen automatisch getest, nog niet met de hand.

## Licentie

MultiZilla valt onder de GNU GPL v3 of later (zie `COPYING`). De emoticons in `multizilla/themes/emesene` komen uit [emesene](https://github.com/emesene/emesene) en vallen onder dezelfde licentie.
Leaflet (`multizilla/web/leaflet`) valt onder de BSD-2-licentie (zie het `LICENSE`-bestand in die map). De kaartgegevens zijn © OpenStreetMap-bijdragers.
