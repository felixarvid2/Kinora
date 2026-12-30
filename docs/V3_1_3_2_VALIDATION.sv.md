# Kinora v3.1 och v3.2 · prov och mätningar

[Färdplanen](../ROADMAP.sv.md#v31--stabilitet-och-prestanda) · [Användarguiden](USER_GUIDE.sv.md#spela-med-ett-tryck-i-strömmar-utvecklingsversion)

Proven gäller utvecklingsgrenen efter v3.0.0. De använder genererade
mediefiler, lokala testservrar, en simulerad mottagare och påhittade
tilläggssvar. De kräver varken ett RD-konto eller en fysisk Chromecast.
De kan inte avgöra hur snabbt en viss tv, ett visst wifi eller en extern
tjänst svarar.

Testmiljön var Debian 13 på x86-64 med AMD EPYC 9V74, en
processorkvot motsvarande fyra kärnor och 16 GiB minne. Vi använde
Node.js 24.22.3, Rust 1.101.0, WebKitGTK 2.52.6 och FFmpeg 7.1.5.
Jämförelserna med v3.0.0 utgår från samma version av varje verktyg.

## v3.1 · Cast och avbrott

I [omtestet av RC1](V3_VALIDATION.sv.md#uppföljning-inför-v300) tog det
19,14 sekunder från en textbegäran vid 42:08 till nästa videobegäran.
Med samma FFmpeg-argument och ett avsiktligt utelämnat stoppkommando
fortsatte FFmpeg att läsa till slutet av provfilen. Det tog 19,18 sekunder.
Med stoppkommandot tog det 0,77 sekunder. Det visar en möjlig orsak till
väntan. Det saknas loggar som kan bekräfta vad som hände i RC1.

Servern följer nu videons tidsstämplar när den läser in en grupp om fyra
textsegment. Den tar med åtta sekunders överlapp före gruppen och två
sekunder efter. När hela tidsfönstret har passerat får FFmpeg 750 ms att
avsluta. Om programmet inte svarar avslutar Kinora processen och godtar
bara WebVTT med filhuvud och avslutad rad. Den yttre tidsgränsen för ett
anrop ligger kvar på 20 sekunder. Testet
`unresponsive_quit_does_not_read_to_the_last_sparse_cue` stänger av indata
till FFmpeg, kontrollerar att den första repliken bevaras och att
processen slutar före nästa avlägsna replik.

### En timme på tidslinjen

Generera [testfilen](../scripts/cast-clock.sh) med FFmpeg och kör
[serverprovet](../crates/kinora-server/src/cast.rs) med en lokal HTTP-källa.
720p-filen i mätningarna var 346 202 276 byte.

```sh
export KINORA_CAST_CLOCK="$PWD/clock-720.mkv"
sh scripts/cast-clock.sh "$KINORA_CAST_CLOCK" --720p
cargo test --locked -p kinora-server --lib server_episode -- --ignored --nocapture
```

Varje segment omfattar fyra sekunder. Provet mäter faktisk arbetstid för
servern, beräknar överföringstiden vid 10 eller 2 Mbit/s och håller högst
24 sekunders buffert. Vid 29 minuter simuleras ett avbrott på fem sekunder
och en ny begäran om samma segment. För undertexterna kontrolleras att
svenska repliker visas vid 0, 12, 15, 29 och 32 minuter och att engelska
repliker saknas. Varje omgång kontrollerar även att texten vid 29 minuter
kan hämtas direkt med mindre än 32 MiB läst från källan.

| Omgång | Segment | Kvalitetsbyten | Längsta ljud och bild | Längsta text | Simulerade spelstopp |
| --- | ---: | ---: | ---: | ---: | ---: |
| Samtidigt med annat arbete | 900 | 12 | 6,44 s vid 19:24 | 1,58 s vid 28:32 | 0,00 s |
| Utan samtidiga byggen | 900 | 12 | 4,78 s vid 46:24 | 1,63 s vid 48:16 | 0,00 s |

I andra omgången tog serverns svar vid **42:08** sammanlagt 2,30 s för
bild och ljud i samma segment samt 0,66 s för undertext. En separat
avkodning av det sparade segmentet efter provet tog 413 ms för 96
videobilder och 159 ms för 189 ljudramar. Dessa två tider inkluderar
varsin FFmpeg-start och ingår inte i mottagarens väntetid.

För texten vid 29 minuter läste servern 12,26 respektive 16,01 MiB i de
två proven. Mätaren räknar även läsning i förväg som avbryts vid sökning.
Serverprovet med lokal HTTP mäter segmentering och buffert. Det motsvarar
inte datatrafiken till en verklig leverantör.

### Länkar, pauser och tidsstämplar

```sh
cargo test --locked -p kinora-network --lib debrid
cargo test --locked -p kinora-server --lib cast::tests
cargo test --locked -p kinora-cast --lib cast_pause_and_sparse_subtitles -- --ignored --nocapture
python3 scripts/check-stream-clock.py
cargo test --locked -p kinora-torrent --lib switching_at_29_minutes
cargo test --locked -p kinora-torrent --lib one_peer_episode -- --ignored --nocapture
cargo test --locked -p kinora-playback --test mpv_playback -- --test-threads=1
```

- Testservern bryter ett svar efter byte 4. Nästa två förfrågningar om
  byte 5–8 får HTTP 503 och 502. Sedan skickas exakt de saknade byten.
  Jämför resultatet med en obruten ström. Kontrollera även att försöken
  upphör vid upprepade fel, HTTP 429 eller en begärd väntetid.
- De extra försöken för HTTP-huvuden gäller enbart samma mediebegäran.
  Väntetiderna är 150 och 450 ms inom ett fönster på fyra sekunder räknat
  från första försöket. Det första försöket har klientens ordinarie
  tidsgränser. En avbruten svarskropp har sedan tidigare en separat
  gräns på två fortsättningar.
- Pausprovet håller klockan still i två minuter, återansluter och läser
  samma segment igen. Jämför innehåll och kontrollera att textningen
  återkommer trots långa luckor. Provet med libmpv öppnar en annan
  kodning av samma avsnitt vid 29 minuter och kontrollerar textspåret.
- Torrentprovet använder en ensam lokal källa med samma genererade fil.
  Sökningen till 29:00 och läsningen av en timme med FFmpeg gick igenom.

### Överlämning via HTTPS

På en isolerad Linuxmaskin med nginx och OpenSSL kan även appens
[överlämning till en parkopplad server](../scripts/test-rd-https.py)
testas. Ange maskinens privata IPv4-adress i `LAN_IP`. Provservern
lyssnar tillfälligt på alla nätverksgränssnitt. Skriptet skapar ett
separat konto och ett tillfälligt certifikat och använder konfigurationen
från [serverguiden](LINUX_SERVER.md).

```sh
cargo build --locked -p kinora-server
python3 scripts/test-rd-https.py target/debug/kinora-server "$LAN_IP"
```

Med en avsiktligt ogiltig RD-länk returnerade servern `needs_phone` och
behöll rätt avsnitt och positionen 29:00. Fjärrkontrollens svar innehöll
ingen spelbar adress. Efter **Stopp** var sessionslistan tom.

### Upprepade läsningar vid Cast från servern

[Skriptet för HTTPS](../scripts/check-stream-clock.py) öppnar tolv
intilliggande fyrasekunderssegment från 29:00. Varje segment får en ny
FFmpeg-process. Provet jämför tidsstämplar och kontrollsummor för både
ljud- och bildpaket mot samma segment direkt från provfilen. Det gör även
en separat sökning genom en simulerad RD-länk som går ut efter första
anropet. Alla jämförelser gick igenom.

| Samma provfil och segment i en körning | HTTPS-svar | Skrivet från testservern |
| --- | ---: | ---: |
| Vanlig läsare, med cache för filhuvud och index | 37 | 153,51 MiB |
| Cast-läsaren på en parkopplad server | 4 | 12,95 MiB |

Cast-läsaren begär först högst 256 KiB och återanvänder högst 32 sidor
à 256 KiB i minnet per indatafil. Om FFmpeg stänger den lokala anslutningen
mellan två segment kan Kinora behålla det pågående HTTPS-svaret i åtta
sekunder. Bara samma session kan använda det och bara en gång, vid exakt
nästa byte och med samma slutposition. Om bytes saknas görs en ny
intervallbegäran. Provet kontrollerar även att gamla sidor försvinner,
att en lucka inte fylls med fel data och att ett inaktivt svar släpps.

Mängden inkluderar data som hann skickas innan sökningar avbröts. Den
varierar med operativsystemets buffertar och överföringshastigheten.
Jämförelsen gäller serverns läsare för RD-länkar. Den säger inget om
dataåtgången för en viss telefon, torrent eller extern tjänst.

## v3.1 · Start, minne och bibliotek

### Startsidan

Bygg v3.0.0 och utvecklingsgrenen med samma Node-version och beroenden.
Ange sökvägen till den äldre versionens `dist` som första argument.
[Skriptet](../scripts/measure-home.py) använder Python med Playwright och
Chromium. Lägg till `--chromium /sökväg/till/chromium` för en lokal installation.

```sh
npm ci
npm run build
python3 scripts/measure-home.py ../kinora-3.0.0/dist dist --runs 30
```

Varje mätning använder en ny webbläsarkontext med en vy på 390 × 844
pixlar. Ordningen mellan byggena växlar. Klockan stannar två bildrutor
efter att den tomma historiken har visats. Mätningen gäller webbvyn med
simulerad tjänst i Chromium 156.0.8078.79. Den omfattar varken start av
Android, Tauri eller en riktig databas.

| 30 starter per bygge och omgång | v3.0.0 median | Utveckling median | v3.0.0 P95 | Utveckling P95 |
| --- | ---: | ---: | ---: | ---: |
| Startsidan, första omgången | 693 ms | 636 ms | 1 456 ms | 1 402 ms |
| Startsidan, omtest | 551 ms | 542 ms | 1 235 ms | 1 441 ms |
| JavaScript utan komprimering, omtest | 802 438 B | 686 437 B | 802 438 B | 686 437 B |
| Skripttid, omtest | 222 ms | 194 ms | 430 ms | 519 ms |
| JS-minne efter skräpinsamling, omtest | 3 029 872 B | 2 914 700 B | 3 038 788 B | 2 914 748 B |
| Startsidan, flyttade tjänster | 507 ms | 472 ms | 875 ms | 875 ms |
| JavaScript utan komprimering, flyttade tjänster | 802 438 B | 686 891 B | 802 438 B | 686 891 B |
| Skripttid, flyttade tjänster | 207 ms | 185 ms | 462 ms | 351 ms |
| JS-minne efter skräpinsamling, flyttade tjänster | 3 029 336 B | 2 912 360 B | 3 038 788 B | 2 915 440 B |

Spelarkontroller, bibliotek och Strömmar laddas när de behövs. Mängden
JavaScript minskade med 14,5 procent i de två första omgångarna. Det
första utvecklingsbygget laddade 686 381 byte. Omtestet inkluderar även
ändringarna av minispelaren. I den tredje omgången, med Stremio och
Real-Debrid i Inställningar, var minskningen 14,4 procent. Alla starter
lyckades och medianen var lägre i samtliga tre prov.
P95, väntetiden som 95 procent av starterna klarade, ökade med cirka
205 ms i omtestet och var i stort sett oförändrad i tredje omgången.
Det finns därför inget säkert stöd för att de långsammaste starterna
går snabbare. Jämför alltid båda byggena i samma körning.

### Linuxappen med WebKitGTK

Bygg appen i två separata arbetskopior med samma verktyg och flaggor.
Kör följande tre kommandon i båda kopiorna. Den optimerade webbvyn
bäddas in i respektive utvecklingsbygge av Rust-programmet.

```sh
npm ci
npm run build
CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p kinora --bin kinora --features tauri/custom-protocol
```

Kör sedan [startprovet](../scripts/measure-linux-startup.py) från den
nya kopian. Det kräver Python med psutil, Xvfb, xauth och dbus-run-session.

```sh
python3 scripts/measure-linux-startup.py ../kinora-3.0.0/target/debug/kinora target/debug/kinora --runs 20
```

Skriptet skapar en egen virtuell bildskärm på 1 440 × 960 pixlar.
Varje start får en tom profil, en ny databas och en ny approcess.
Efter en uppvärmning per bygge växlar startordningen mellan omgångarna.
Var 50:e millisekund kontrollerar provet att de två rubrikerna och den
orange knappen på den tomma hemskärmen har ritats upp. En sekund senare
mäts minnet för appen och dess underprocesser, inklusive WebKit. Delat
minne räknas i proportion till antalet processer som använder det (PSS).

| 20 starter per bygge | v3.0.0 | Utvecklingsbygget med flyttade tjänster |
| --- | ---: | ---: |
| Start, median | 4 100 ms | 3 968 ms |
| Start, P95 | 5 382 ms | 5 567 ms |
| Start, längst | 6 211 ms | 5 576 ms |
| Startfel | 0 | 0 |
| Processernas PSS, median | 294,17 MiB | 296,46 MiB |
| Processernas PSS, P95 | 295,97 MiB | 298,30 MiB |

Utvecklingsbygget blev klart först i 10 av 20 par. Medianen sjönk
med 132 ms medan P95 steg med 185 ms. Medianen för minnesanvändningen
ökade med 2,29 MiB. Skillnaden i starttid varierar för mycket för att
dra en säker slutsats om en förbättring. Tvåsekundersmålet för v4.0
återstår att visa i ett optimerat appbygge.

Provet använder X11 med programvarurendering och tömmer inte Linux
filcache. Det mäter en annan arbetslast än Chromiumprovet och säger
inget om starttiden på Android eller med grafikacceleration.

### Stora bibliotek

Kör [samma provfil](../src/services/streamLibrary.perf.test.ts) i båda
arbetskopiorna. Kopiera in just provfilen i v3.0.0 före jämförelsen.

```sh
KINORA_MEASURE_LIBRARY=1 npm test -- --reporter=default --maxWorkers=1 src/services/streamLibrary.perf.test.ts
```

Varje besök lägger till 200 filmer åt gången, upp till 50 000. Med 100
sparade strömmar har var femhundrade film en motsvarande länk. Testet
kontrollerar antalet träffar efter varje sida. Tiden gäller bara
[matchning och sammanslagning](../src/services/streamLibrary.ts).
Hämtning från databasen, bildvisning och rendering ingår inte.

| Bibliotek | Besök | Totalt för 250 sidor före → efter | P95 för en sida före → efter |
| --- | ---: | ---: | ---: |
| Lokala filmer | 1 | 9 899,67 → 0,89 ms | 91,36 → 0,01 ms |
| Lokala filmer | 2 | 7 692,34 → 0,60 ms | 72,25 → 0,01 ms |
| Filmer och strömmar | 1 | 8 086,81 → 1 526,75 ms | 75,76 → 13,82 ms |
| Filmer och strömmar | 2 | 8 761,07 → 1 183,19 ms | 70,45 → 9,57 ms |

Utan strömlänkar återanvänder Kinora listan direkt. Tider närmare noll
än en millisekund visar främst kostnaden för själva mätningen. Med länkar
jämförs bara lokala titlar för relevanta årtal. Högsta uppmätta
JavaScript-minne i Vitest över alla fyra besöken sjönk från 348 till
116 MiB. Stickprov efter varje anrop inkluderar testramverket och
påverkas av när minnet frigörs.

### Vad sparas lokalt?

| Data | Gräns och kontroll |
| --- | --- |
| Sökresultat från inbyggda Open Streams | Högst 32 offentliga katalogsidor i två minuter, sammanlagt 2 097 152 UTF-16-kodenheter. Egna sidor och spelbara länkar ingår inte. |
| Offentlig titelinformation från Cinemeta | Högst 12 poster per tilläggsinstans i en minut och 1 048 576 UTF-16-kodenheter. Kontroll av adress, titeltyp och id före lagring. |
| HTTP-svar i SQLite | Första skrivningen och därefter ungefär var 4 MiB eller 128 små svar rensas gamla poster. Efter rensning högst 4 096 poster och 64 MiB svar. Svar över 4 MiB sparas inte. |
| Affischer och bakgrunder från parkopplad server | Förnyas efter sju dagar. Vid hämtning rensas äldre kopior efter 30 dagar eller när 1 024 filer eller 128 MiB överskrids. Bilder som ingår i det aktuella svaret skyddas och kan tillfälligt överskrida gränsen. |

### Kontrollera felsökningsrapporten

1. Öppna **Inställningar → Om** och slå på mätning. Starta en video och
   framkalla ett källfel. Spara rapporten i en ny JSON-fil.
2. Kontrollera att filen bara innehåller version, operativsystem, arkitektur,
   starttider, Cast-mätningar och fasta felräknare. Sök efter titel,
   sökväg, användarnamn, enhetsnamn, nätverksadress och token. Inget av
   detta ska finnas med. Kinora skickar inte rapporten någonstans.
3. Prova att spara till samma fil. Originalet ska vara oförändrat. Slå av
   mätningen och kontrollera att de insamlade uppgifterna försvinner ur
   minnet. En fil du redan har sparat blir kvar.

## v3.2 · Spela med ett tryck

Använd en testprofil med ett avsnitt som har engelskt tal och svensk text.
Låt ett testtillägg erbjuda två filer av samma klippning, en förlängd
version, fel avsnitt och en vanlig torrent.

| Prov | Förväntat resultat |
| --- | --- |
| Ny film | **Spela** visar varför filen valdes. **Välj källa** ger hela den manuella listan för valt filter. |
| Serie med flera påbörjade avsnitt | Det senast påbörjade avsnittet föreslås. Om alla påbörjade är klara föreslås första osedda. |
| Paus vid 29 minuter | **Fortsätt** återanvänder den öppna spelaren. Efter omstart används samma katalog-id och sparad tid. Kontrollera ljud och undertexter när spårens nummer ändras. |
| Utgången RD+- eller HTTPS-länk | Högst två alternativa källor före godkänd start. Filen för fel avsnitt och den förlängda klippningen hoppas över. Inga lokala torrentanrop eller nya RD-överföringar. |
| Ingen tillåten källa | Manuell lista. Kontrollera **Endast RD+** samt en storleksgräns med okänd filstorlek. |
| Inloggningsfel, nätfel eller anropsgräns | Visa felet. Ingen automatisk övergång till annan källa. |
| Långsamt tillägg | Redan tillgängliga källor går att välja. Vid snabbstart från biblioteket kan en sparad eller föredragen källa få upp till 1,2 sekunder extra. |
| Avbryt, backa eller välj själv | En försenad kontroll får inte starta en annan film, byta källa eller flytta användaren tillbaka till spelaren. |
| Nästa avsnitt | Behåll valt ljud när det finns. Fortsätt med samma regler för tillåtna källor och molnöverföringar. |
| Android TV | Öppna en serie med fjärrkontrollen. Kontrollera att **Spela** har fokus på rätt avsnitt. Gå åt höger och tryck **OK** för att välja källa. **Bakåt** återställer rätt affisch. Öppna samma titel igen och starta med **OK**. |
| Två profiler | Ändra gränser och spela upp en fil i profil A. Kontrollera att profil B behållit sina val. Stäng av inlärning i A och kontrollera att dess formathistorik tömts. |

Tillägg kan utelämna språk och klippning. Kinora jämför kända uppgifter och
filnamn och använder spelarens kontroll av speltid vid återupptagning.
Okänd metadata ger ingen garanti för att två utgåvor är identiska.

## Real-Debrid och Stremio i Inställningar

1. Öppna **Strömmar**. Kontrollera att knapparna för att hantera kontot
   och tilläggen är borta. Öppna **Inställningar → Strömmar**
   (`/settings/streams`).
2. Öppna **Real-Debrid** med **OK**. Tryck på **Bakåt** och kontrollera
   att fokus är kvar på **Real-Debrid**. Upprepa för **Stremio-tillägg**.
3. I en testprofil utan anslutning, välj att ansluta från Stremio.
   Kontrollera att du kommer tillbaka till tilläggen efter anslutningen
   och att Torrentio fortfarande kräver ett aktivt medgivande.
4. Lägg till en testleverantör. Öppna en titel i **Strömmar** och
   kontrollera att dess källor går att välja. Kontrollera att RD+-filtret
   fungerar när RD+ är aktiverat. Ta bort testleverantören i inställningarna
   och kontrollera att källorna försvinner vid nästa besök.

Testerna för [anslutningar](../src/components/RealDebrid.test.tsx),
[inställningar](../src/pages/Settings.test.tsx) och
[fjärrkontroll](../src/tv.test.tsx) använder simulerade svar utan
någon riktig API-nyckel. I Chromium provades även **Bakåt** efter
båda dialogerna i svensk mobilvy och i tv-läge. Linuxappen kördes
med en ny profil och en egen tom GNOME-nyckelring utan nätåtkomst.
Där gick det att öppna och stänga både formuläret för API-nyckeln och
formuläret för tillägg. Utan nyckelring visade Real-Debrid ett fel.

[Androidprovet](../scripts/android-app-test.mjs) kontrollerar även de
tomma fälten i en ny installation, bredden på den svenska
inställningssidan och fokus efter **Bakåt** på tv. Den utökade delen
av emulatorprovet är ännu inte körd.

## Övriga kontroller

Kör från projektets rot med de [vanliga byggverktygen](../CONTRIBUTING.md)
installerade. Kör tidsmätningarna separat så att byggena inte påverkar dem.

```sh
npm run typecheck
npm run build
npm test -- --maxWorkers=1
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --no-fail-fast -- --test-threads=2
```

| Lokal kontroll | Resultat i utvecklingsgrenen |
| --- | --- |
| Typkontroll och produktionsbygge av webbvyn | Godkända. Vite varnade för storleken på ett JavaScript-paket. |
| Vitest | 531 godkända i 53 filer |
| Rustfmt och Clippy med varningar som fel | Godkända |
| Ordinarie Rust-svit | 571 godkända, 14 frivilliga prov utelämnade av standardkommandot |
| Fem av de frivilliga Rust-proven, körda separat | Godkända. Paus med gles text, en timmes serversegment, HTTPS med länkförnyelse, överlämning via HTTPS och uppspelning från en ensam torrentkälla. |

[Tester för Strömmar](../src/pages/Streams.test.tsx) täcker bland annat
förnyelse vid 29 minuter och avbrutna starter.
[Källvalet](../src/services/automaticSource.test.ts) testas separat med
två profiler. [Spelarprovet med libmpv](../crates/kinora-playback/tests/mpv_playback.rs)
byter fil och spårnummer och kontrollerar att samma undertext återupptas.
I Chromium testades även svenska i en mobilvy på 390 × 844, engelska på
dator och Android TV-läget med tangentbord i 1 280 × 720. Testkatalogen
och spelaren var simulerade i dessa tre vyer.
