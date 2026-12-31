# Kinora 4.0.0 · ett avsnitt med ett tryck

[Färdplan](../ROADMAP.sv.md) · [Användarguide](USER_GUIDE.sv.md) · [Serverns API](SERVER_API.md)

## Resultat i testmiljön

Varje rad omfattar 20 försök. Tiderna anges i millisekunder. P95 är det
19:e värdet i stigande ordning. Kolumnen **Över** räknar försök som tog
minst så lång tid som gränsen. Alla försök i tabellen gav ett användbart
resultat. Mätningarna är separata prov av varje led i uppspelningen.

| Händelse | Mål | Median | P95 | Över |
| --- | ---: | ---: | ---: | ---: |
| Linuxapp, ny användarkatalog | 2 000 | 2 626 | 3 651 | 19 |
| Linuxapp, ny profil med systemcache | 2 000 | 1 985 | 2 199 | 8 |
| Linuxapp, befintlig profil | 2 000 | 1 796 | 2 113 | 5 |
| Hemsida i ny Chromium-profil | 2 000 | 463 | 738 | 0 |
| Synlig sökträff ur minnet | 300 | 136 | 163 | 0 |
| Synlig sökträff vid 200 ms simulerad svarstid | 1 500 | 360 | 447 | 0 |
| Första bild från verifierad medielänk i RD-läsaren | 3 000 | 120 | 195 | 0 |
| Torrent med en lokal fildelare | 8 000 | 403 | 493 | 0 |
| Rätt bild vid 29:00 via HTTPS-proxyn | 4 000 | 164 | 376 | 0 |
| Automatisk Cast från början, spelande | 4 000 | 370 | 670 | 0 |
| Förberett nästa avsnitt, från öppnad läsare | 2 000 | 130 | 195 | 0 |
| Sparad position mellan två anslutna klienter | 3 000 | 16,2 | 35,5 | 0 |
| Återanslutning till sparad position | 5 000 | 6,2 | 24 | 0 |
| HTTP 410, ny länk och avkodad bild vid 29:00 | 5 000 | 177 | 358 | 0 |

Miljön var Linux x86-64, AMD EPYC 9V74, fyra processorkärnor enligt
miljöns kvot, 16 GiB minne, FFmpeg 7.1.5 och Chromium 156. Programmen
kördes lokalt med varm filcache. Rust kördes i utvecklingsläge.
Inga privata bibliotek, riktiga RD-konton eller fysiska mottagare användes.

### Kontroller av koden

- 621 gränssnittstester i 66 filer godkändes. Typkontroll och produktionsbygge
  för webbvyn gick igenom. Vite varnade för storleken på JavaScript-filen
  för huvudsidan (601 kB minifierad, 192 kB komprimerad).
- 626 Rust-tester godkändes inklusive omprovet av API-dokumentationen.
  Det provet hittade först att den nya ändringsrutten saknades i tabellen.
  Efter rättningen gick alla fem dokumentationsprov igenom. Ordinarie
  Rust-körning uteslöt 16 specialprov. Bland dem kördes Cast och avkodning
  med egna testfiler enligt nedan.
- Rusts formateringskontroll och Clippy för hela arbetsytan och appens
  Androidbibliotek för ARM64 gick igenom.

### Start och sökning

[Hemsidesprovet](../scripts/measure-home.py) öppnar en ny webbläsarkontext
med den byggda webbvyn och en tom testprofil. Det mäter till två bildrutor
efter det första historiksvaret. Tiden för att starta en ny operativsystemsprocess
ingår endast i Linuxproven.

**Linux når ännu inte tvåsekundersmålet vid P95.** Varje start kör hela
appen med den produktionsbyggda webbvyn i WebKitGTK, en egen virtuell
X11-skärm på 1 440 × 960 pixlar och mjukvarurendering. Linuxbiblioteken
monteras i en isolerad miljö för varje process. Provet väntar på text i
två rubriker och den orange knappen för att öppna en fil. Efter ytterligare
en sekund kontrolleras att fönstret är kvar och processernas gemensamma
minnesanvändning mäts med PSS. Medianen var 293 MiB med ny användarkatalog
och 290 MiB med befintlig profil.

Med ny användarkatalog måste systemet också skapa cache för typsnitt och
GStreamer. Provet med systemcache behåller bara dessa två mappar från
uppvärmningen. Kinoras databas, inställningar och WebKits lagring är
fortfarande nya. I provet med befintlig profil startas processen om med samma
tomma Kinora-bibliotek. Före ändringen som skjuter upp nätverksklienternas
start var median/P95 2 909/3 434 ms med ny användarkatalog och 1 880/2 496 ms
med befintlig profil. Spridningen är stor. Fem orienterande starter av
det publicerade 3.9.0-paketet med ny användarkatalog gav medianen 2 799 ms.
Det paketet var optimerat, så tiderna kan inte användas för en direkt
versionsjämförelse. I [Linuxjobbet](../.github/workflows/ci.yml) mäts
även den installerade versionen med och utan systemcache. Kontrollera
tiderna i jobbsammanfattningen inför släpp. En utebliven mätning eller
ett överskridet tidsmål stoppar inte CI. Installations- och uppspelningstesterna
är fortsatt obligatoriska.

[Sökprovet](../scripts/measure-search.py) mäter från inmatningen tills en
klickbar knapp med rätt titel har ritats upp. Det kontrollerar att alla
20 nya sökningar hämtade data och att ingen av de 20 upprepningarna behövde
ett nytt anrop. Vid första körningen, samtidigt med Rust-bygget och andra
tester, var median/P95 för nätprovet 403/725 ms och för cacheprovet
147/472 ms. Två cachade sökningar gick över 300 ms. Tabellen visar
omprovet utan parallell kompilering. Inget prov mäter en extern söktjänst.

### Video och Cast

Testfilmen är [den genererade 720p-klockan](CAST.md) med flera ljud-
och textspår. Varje försök startar FFmpeg och kräver en avkodad bild.
Vid 29 minuter kontrolleras bildmarkeringen för scenen. HTTPS-provet
använder en lokal TLS-server med testcertifikat, en ny läsare per försök
och en delad HTTP-klient. RD-provet börjar när medielänken redan finns.
Leverantörens sökning, konto och upplåsning ingår inte. I provet med
förberett avsnitt har den första medieförfrågan redan godkänts.
Torrentprovet använder en ny klient, en lokal källa med hela filen och
en tom nedladdningsmapp. Extern fildelning kan ta längre tid.

Simulerad Cast-mottagare med 20 nya starter per kombination.
Varje cell anger median / P95 i ms. Alla 240 startade inom fyra sekunder.

| Inställning | Vid start | Vid 12:00 | Vid 29:00 |
| --- | ---: | ---: | ---: |
| Automatisk, spelar | 370 / 670 | 546 / 711 | 409 / 613 |
| Automatisk, pausad | 329 / 548 | 489 / 702 | 410 / 565 |
| Mobil, spelar | 643 / 1 019 | 720 / 933 | 925 / 1 260 |
| Mobil, pausad | 663 / 842 | 1 004 / 1 406 | 970 / 1 264 |

### Två profiler och avbrott

- I [hemsidesprovet](../scripts/test-home-series.py) följde tv-profilen
  testserien Skärgården. Ett tryck på Spela öppnade S01E01, Vid bryggan.
  Provet använder en lokal katalog och en simulerad spelare utan Kinora Server.
- [Skärmbytet](../scripts/test-screen-transfer.py) kördes med Kinora Server,
  en simulerad Cast-mottagare och Linuxspelaren. Två konton med tre avsnitt
  vardera började vid 12:00, tappade anslutningen och fick en återkallad länk.
  Alla sex fortsatte vid 29:00 med engelskt ljud och svensk text.
- [Synkprovet](../scripts/measure-profile-sync.py) använder två separata
  inloggningar på samma konto. Tiden löper från avsändarens skrivning tills
  mottagaren läst exakt samma position. Vid återanslutning börjar mätningen
  med första anropet efter att mottagaren varit frånkopplad. Operativsystemets
  nätverksdetektering och ritning av hemskärmen ingår inte.
- [Spelarproven](../src/stores/player.preload.test.ts) täcker paus, stopp,
  nätbyte, mobilgränser, felaktig språkversion, utgåva, sparad position och
  skillnaden mellan en utgången länk och en nekad åtkomst. Tidigare valda
  språk matchas mot den nya filens spår. Prova manuellt vid okänd klippning.
- I [webbspelaren](../scripts/test-server-web.py) kontrollerades två konton,
  gemensam uppspelning, behörigheter, ljudbyte, inbäddade och externa
  undertexter, HLS-spolning, säkerhetskopior och tillgänglighet med axe.

### Uppgradering från 3.9.0

De två tidigare Debianpaketen kontrollerades mot den publicerade
SHA256SUMS.txt och packades upp i en tillfällig mapp. Serverprovet bevarade
konto, inloggning, kö och 29:00 för både bibliotek och Strömmar. Både
den äldre och den nya säkerhetskopian gick att återställa i 4.0. Den
ursprungliga kopian gick också att öppna igen i 3.9.0. Använd alltid en
kopia från rätt version vid återgång.

För Linuxappen användes programmet från 3.9.0-paketet följt av det nya
Tauri-bygget i samma isolerade användarkatalog. En tio sekunder lång
testfilm spelades till slut före och efter bytet och efter återställning.
Databaskontroll, bibliotek, historik, köpost och strömmens position 29:00
godkändes i alla tre steg. Provet installerade inga systempaket.

Uppgraderingsproven i CI utgår nu från publicerade och kontrollsummerade
3.9.0-paket för Android, Windows, Debian och Flatpak. Själva installationerna,
Android-emulatorn och Wayland-provet för Flatpak ingick inte i den lokala
körningen. Dessa resultat behöver kontrolleras när grenen körts i GitHub
Actions. Fysiska enheter är frivilliga.

### Köra om proven

Kör från projektroten. Använd Python med Playwright, Chromium, FFmpeg,
OpenSSL och Rust. För Linuxstart behövs även Xvfb, xauth, dbus-run-session
och Python-paketet psutil. För videoproven behövs sökvägen till klockfilen i
`KINORA_CAST_CLOCK`. Kör varje prestandaprov separat.

```sh
npm run typecheck
npm test -- --maxWorkers=2
npm run build
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --no-fail-fast -- --test-threads=2
cargo build --locked -p kinora-server
cargo build --locked -p kinora --bin kinora --features tauri/custom-protocol
python3 scripts/measure-linux-startup.py target/debug/kinora --runs 20
python3 scripts/measure-linux-startup.py target/debug/kinora --runs 20 --returning
python3 scripts/measure-linux-startup.py target/debug/kinora --runs 20 --system-cache
python3 scripts/measure-profile-sync.py target/debug/kinora-server
python3 scripts/measure-home.py dist --runs 20 --chromium /usr/bin/chromium
python3 scripts/measure-search.py /usr/bin/chromium
python3 scripts/test-home-series.py --chromium /usr/bin/chromium
python3 scripts/test-server-web.py target/debug/kinora-server --chromium /usr/bin/chromium --axe
KINORA_MEASURE_FRAMES=1 python3 scripts/check-stream-clock.py
KINORA_MEASURE_FRAMES=1 cargo test --locked -p kinora-torrent one_peer_episode -- --ignored --nocapture
cargo test --locked -p kinora-cast cast_startup_matrix -- --ignored --nocapture
```
