# Kinora v3.3–v3.9 · prov och resultat

[Färdplan](../ROADMAP.sv.md) · [Användarguide](USER_GUIDE.sv.md) · [Kinora Server](LINUX_SERVER.md) · [Cast](CAST.md)

Proven gäller utvecklingsgrenen. Appen och servern behöll versionsnumret
3.2.0 under proven. Vi använde tillfälliga bibliotek, genererade videoklipp
och separata testkonton. Alla Cast-mottagare i resultaten är simulerade.
Webbspelaren ingår i Kinora Server. Apparna behåller samma plattformar.

| Prov | Resultat i testmiljön |
| --- | --- |
| [Uppgradering från v3.2.0](#byta-från-v320-och-återställa) | Linuxappen och servern behöll positionen 29:00 även efter återställning. |
| [Hemsidan i Chromium](#kallstart-av-hemskärmen) | Alla 20 starter tog under två sekunder. Medianen ökade med 79 ms. |
| [Start på simulerad Chromecast](#tid-till-rätt-scen-vid-cast) | 240 av 240 starter visade rätt scen och svensk text. |
| [En timme från appen](#en-timme-från-appen) | Efter avbrottet kom rätt scen och text tillbaka på 1,92 sekunder. |
| [En timme från servern](#en-timme-från-servern) | 900 segment och 12 kvalitetsbyten utan beräknade spelstopp. |
| [Byte från Cast till Linux](#byte-från-cast-till-linux) | Tre avsnitt per konto behöll språk och position. |
| [Docker och Compose](#docker-och-compose) | Skrivskyddade medier, två säkerhetskopior och bevarat konto efter omstart. |
| [Undertexter i webbspelaren](#undertext-över-en-långsam-nätverksdelning) | Svensk text vid 29:00 efter 3,55 MB läst från den långsamma testkällan. |

## Så kördes proven

Testmiljön körde Debian 13 på x86-64 med AMD EPYC 9V74, en
processorkvot motsvarande fyra kärnor och 16 GiB minne. Vi använde
Node.js 24.22.3, Rust 1.101.0 och FFmpeg 7.1.5. Kör kommandona från
projektets rot med beroendena i [byggguiden](../README.md#1-install-the-dependencies) installerade.
Välj en tom datakatalog och använd separata konton för egna prov.

I den ordinarie Rust-körningen klarade 625 tester sina kontroller.
Av de 16 tester som begärs separat gick 14 igenom. Ett externt test
misslyckades och ett saknade nyckel. Se [nätproven](#externa-nätprov).
Formatering och Clippy gick igenom för hela arbetsytan. Androids
ARM64-kod kontrollerades också med Clippy.

Typkontrollen, produktionsbygget och samtliga 611 gränssnittstester
i 66 testfiler gick igenom. Körningen använde en testprocess. Vid
parallella byggen på samma dator kunde tidigare prov börja leta efter
kontroller innan rätt vy hade laddats. De berörda proven väntar nu in
vyn. Tidsgränserna är oförändrade.

```sh
npm run typecheck
npm test -- --maxWorkers=1
npm run build
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --no-fail-fast -- --test-threads=2
```

I [Linuxappens prov](../e2e/library.mjs) öppnade WebKitGTK bland annat
en matchad serie med affisch, startade nästa avsnitt automatiskt, spelade en film
från en lokal Kinora-server och växlade till svenska. Axe hittade inga
överträdelser i elva vyer som provades i både mörkt och ljust läge.
Alla 120 kontrollerade tabbsteg i filmbiblioteket, en films detaljvy
och uppspelningsinställningarna visade en fokusmarkering.

### Externa nätprov

- Linuxappen hämtade den senaste stabila Debianfilen från GitHub i en
  tillfällig mapp. Uppdateringsprovet installerade ingenting.
- Servern matchade en serie via TVmaze. Provet av TVmaze och MusicBrainz
  fick först HTTP 503 från MusicBrainz och gick igenom vid omkörning.
- [Exempeltilläggets direktanrop](../crates/kinora-plugins/tests/host.rs)
  till TVmaze misslyckades vid två försök. Miljön använde en HTTPS-proxy.
  Tilläggsvärden gör egna adresskontroller och använder ingen proxy.
  Samma sökning via miljöns vanliga nätverksväg gav rätt svar. I ett
  separat prov läste den byggda WebAssembly-modulen det sparade svaret
  och gav rätt titel, år och affischadress. Direktanslutningen är oprövad
  i ett nät utan proxy.
- TMDB:s externa matchningsprov kördes inte eftersom testnyckel saknades.
  Proverna av RD+, Trakt och AniList använde lokala svar och testkonton.

```sh
cargo test --locked -p kinora --lib linux_updates::tests::live_download -- --ignored
cargo test --locked -p kinora-server --test cli match_finds_a_show_on_tvmaze -- --ignored
cargo test --locked -p kinora-metadata --test matching live_tvmaze_and_musicbrainz -- --ignored
cargo test --locked -p kinora-plugins --test host the_example_plugin_finds_a_show_on_tvmaze -- --ignored
```

### Byta från v3.2.0 och återställa

De två publicerade Debianpaketen för v3.2.0 kontrollerades mot
utgåvans kontrollsummor och packades upp i en separat mapp. Proven
växlade mellan programfilerna med en tillfällig datakatalog. De
omfattade varken installation i systemet eller ändringar av tjänster.

- **Linuxappen** spelade ett testklipp från början till slut i v3.2.0,
  efter bytet till utvecklingsbygget och efter återställning.
  [Uppgraderingsprovet](../scripts/test-linux-upgrade.py) kontrollerade
  även bibliotek, historik, kö, databasens integritet och sparad
  position vid 29 minuter.
- **Kinora Server** behöll kontot, inloggningen, kön och två positioner
  vid 29 minuter. Webbspelaren fick rätt starttid och läste de begärda
  256 byten. När spelaren stängts avvisades samma adress med HTTP 404.
  Detta fungerade även efter återställning av en kopia av datakatalogen
  från vardera versionen. Originalkopian gick att öppna i v3.2.0 igen.
  De schemalagda databaskopiorna nedan rensar aktiva inloggningar.

## v3.3 och v3.4 · hem och serier

- **Hemsidan** samlar lokala titlar, serverbibliotek och Strömmar.
  Ändra ordning på raderna och dölj en rad i den ena profilen.
  Öppna den andra profilen och kontrollera att dess egen ordning finns kvar.
- **Samma film** från flera källor ska ge ett kort när identiteten är
  entydig. Olika årtal, klippningar och avsnitt ska gå att välja var för sig.
  Bryt nätet och kontrollera att lokala kort fortfarande går att spela.
- **Följ en serie** och kontrollera kommande datum, antal avsnitt och
  markeringen för nya avsnitt. Säsongerna uppdateras medan appen är igång.
  Dölj avslöjanden och kontrollera även bilderna i förhandsvisningen.
  Kalendern utgår från tillgängliga sändningsdatum.
- **I spelaren** går det att avbryta nedräkningen till nästa avsnitt.
  Ett känt intro kan hoppas över automatiskt när användaren valt det.
  En uppskattad tid kräver ett aktivt val.

```sh
npm run build
npm test -- src/pages/Home.test.tsx
python3 scripts/test-home-series.py --chromium /usr/bin/chromium
```

Webbproven använder Python med Playwright. Ange sökvägen till Chromium
på den aktuella datorn. [Proven av hemskärmen](../src/pages/Home.test.tsx)
simulerar nätavbrott och en server som aldrig svarar. De kontrollerar även
att ett nedladdat avsnitt går att spela när internet är avstängt.

I provet med Chromium fick både affischer och knappar plats i de fem
vyerna för radordning, serier, hem, kalender och nästa avsnitt. Vyerna
provades vid 1360 × 820, 390 × 844 och 1280 × 720 bildpunkter. Mobilvyn
använde svenska. Efter ett tryck på Bakåt på tv:n fick kalenderknappen
tillbaka fokus.

### Kallstart av hemskärmen

[`measure-home.py`](../scripts/measure-home.py) växlade mellan v3.2.0
och utvecklingsversionen i Chromium 156.0.8078.79. Varje försök fick en
ny webbläsarkontext vid 390 × 844 bildpunkter. Byggena levererades från
lokala filservrar med varm filcache. Provet använde ett tomt testbibliotek
och mätte fram till två bildrutor efter visad tom historik. Tiden för att
starta själva operativsystemets appfönster ingår inte. Ett separat lokalt
Cast-prov med kopiering av video pågick under mätningen.

| Version | Försök | Median | 95:e percentil | Minst 2 s | Startfel |
| --- | ---: | ---: | ---: | ---: | ---: |
| v3.2.0 | 20 | 803 ms | 2 059 ms | 2 | 0 |
| Utvecklingsversion | 20 | 882 ms | 1 540 ms | 0 | 0 |

Mediantiden ökade med 79 ms. Den långsammaste nya starten tog 1 666 ms.
Startens JavaScript minskade från 686 914 till 647 098 byte före
komprimering. Medianen för JavaScript-minne efter skräpinsamling ökade
från 2 915 422 till 3 088 138 byte. Mätningen gäller detta prov med
engelskt gränssnitt. En större samling och andra enheter kan ge andra tider.

Bygg båda versionerna med `npm run build` i separata mappar. Ange den
äldre versionens `dist` som första mapp.

```sh
python3 scripts/measure-home.py --chromium /usr/bin/chromium --runs 20 ../kinora-3.2/dist dist
```

## v3.5 · ljud och undertexter

- Sök hos flera aktiverade leverantörer. Filtrera bort fel avsnitt och behåll
  språkvalet vid nästa avsnitt. Appspelaren kan visa två textspår. Cast
  använder det primära spåret.
- På ett genererat klipp hittar analysen en förskjutning i båda riktningarna
  (−1,64 och +3,28 sekunder). Tystnad och tvetydiga mönster ska avvisas.
  Granska förslaget innan det tillämpas. Översättning till svenska är frivillig.
  Vald översättningstjänst tar emot texten när användaren godkänner det.
- Ett PGS-spår i en film bränns in av servern vid Cast i automatisk kvalitet.
  Provet hämtar segment i annan ordning än de spelas och kontrollerar bild,
  text, positiv och negativ fördröjning samt ljudets och videons tidsstämplar.
  Dialogläge och nattläge provas i appen. Android använder de ljudeffekter
  som enhetens ljudväg erbjuder.

```sh
cargo test --locked -p kinora-media --lib caption_sync
cargo test --locked -p kinora-server --lib cast::picture_tests
cargo test --locked -p kinora-playback --test mpv_playback -- --test-threads=1
```

## v3.6 · Cast

**15 minuter och 5 sekunder i normal hastighet** kördes med serverprogrammet
från Docker-avbilden, FFmpeg på Linuxvärden och en simulerad mottagare.
Servern skickade 228 segment utan anrop från telefonen under provsträckan.
Återanslutning och paus tog 98 ms i denna körning.
Provet bytte ljud på en pausad scen, slog av och på
WebVTT och startade nästa avsnitt med engelskt ljud, svensk text och
500 ms fördröjning. Återkallad åtkomst kontrollerades sist.

Välj datorns privata IPv4-adress i variabeln `LAN_IP` i ett isolerat testnät.
Skriptet kör både servern och den simulerade mottagaren på testdatorn.

```sh
cargo build --locked -p kinora-server
python3 scripts/test-owned-cast.py target/debug/kinora-server "$LAN_IP" --web-tracks --queue --seconds 905
python3 scripts/test-cast-receiver.py --chromium /usr/bin/chromium
```

Webbprovet ersätter Googles Cast Application Framework med en lokal
testversion av dess gränssnitt. Googles standardmottagare är förvald.
En egen mottagare på en tv kräver [HTTPS och registrering](CAST.md).
Provet mäter servern och protokollet. Den fysiska bildvisningen är oprövad.

### Förbered testfilen en gång

[`cast-clock.sh`](../scripts/cast-clock.sh) skapar en 61 minuter lång
720p-film med två ljudspår, bildmarkeringar och glest placerade
undertexter på svenska och engelska. Låt `KINORA_CAST_CLOCK` peka på
samma fil i resten av proven för Cast, källbyte och webbtextning.
Filmen tog cirka 330 MiB i denna körning.

```sh
export KINORA_CAST_CLOCK="$(mktemp -d)/clock-720.mkv"
sh scripts/cast-clock.sh "$KINORA_CAST_CLOCK" --720p
```

I provet med en paus på två minuter fick en ny anslutning exakt
samma videodel. Efter en längre lucka kom den svenska repliken tillbaka
vid 60 minuter utan att gammal text visades under uppehållet.

```sh
cargo test --locked -p kinora-cast --lib cast_pause_and_sparse_subtitles -- --ignored --nocapture
```

### Tid till rätt scen vid Cast

[Startprovet](../crates/kinora-cast/src/protocol/receiver_tests/startup.rs)
använde samma 720p-film och en simulerad mottagare på datorn.
Testet startade om FFmpeg för varje försök. Tiden omfattar anslutning,
hämtning av första videodelen, kontroll av svensk text och avkodning
av första bilden. Varje mätpunkt har en särskild bildmarkering. Provet
kontrollerade också pausläge och att positionen låg inom en sekund från
den valda tiden. Ett längre prov med kopiering av video pågick samtidigt.

Alla 240 försök klarade tidsgränserna på fem sekunder vid kopiering och
tio sekunder vid omkodning. Varje rad omfattar 20 starter under pågående
uppspelning och 20 starter från paus. Tiderna anges i millisekunder.

| Videoläge | Scen | Spelar, median | Spelar, p95 | Paus, median | Paus, p95 | Fel |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Kopiering | 00:00 | 817 | 1 925 | 919 | 1 824 | 0 |
| Kopiering | 12:00 | 1 639 | 2 267 | 1 063 | 2 166 | 0 |
| Kopiering | 29:00 | 989 | 1 799 | 1 044 | 1 658 | 0 |
| Omkodning 720p | 00:00 | 1 886 | 3 390 | 1 914 | 2 599 | 0 |
| Omkodning 720p | 12:00 | 1 620 | 2 442 | 1 736 | 3 148 | 0 |
| Omkodning 720p | 29:00 | 1 693 | 2 682 | 1 590 | 2 308 | 0 |

Tiderna gäller den lokala testkedjan. Val av enhet, tv:ns uppstart
och väntan på en extern källa ingår inte.

```sh
cargo test --locked -p kinora-cast --lib cast_startup_matrix -- --ignored --nocapture
```

### En timme från appen

Med normal läshastighet och samma film kontrollerade
[`sender_episode`](../crates/kinora-cast/src/protocol/receiver_tests/startup.rs)
minst 1 800 videodelar och lika många textdelar. Vid 29 minuter
avbröts hämtningen i fem sekunder. En ny HTTP-klient begärde samma del.
Den avkodade bilden innehöll rätt markering och den svenska repliken
kom tillbaka efter 1,92 sekunder från återanslutningen.

Både position och språk kontrollerades på mottagarsidan. Provet läste
videodelarna successivt och avkodade den kritiska scenen vid avbrottet.
Hela körningen tog 59 minuter och 49 sekunder.

```sh
cargo test --locked -p kinora-cast --lib sender_episode -- --ignored --nocapture
```

### En timme från servern

[Serverprovet](../crates/kinora-server/src/cast.rs) använde samma film
över lokal HTTP. FFmpeg skapade 900 segment om fyra sekunder. Provet
mätte serverns arbetstid och beräknade överföringstiden vid 10 och
2 Mbit/s med högst 24 sekunders buffert. I början pågick även provet
från appen. Serverprovet kördes så fort delarna blev klara. Det tog
25 minuter och 59 sekunder att bearbeta en timmes video.

Den simulerade mottagaren växlade kvalitet 12 gånger. Vid 29 minuter simulerades
ett avbrott på fem sekunder. Servern skickade samma segment igen.
Bufferten räckte hela timmen. Den beräknade stopptiden var 0,00 sekunder.

- Längsta väntan på ett segment med ljud och bild var 4,12 s vid 05:32.
- Längsta väntan på ett textsegment var 1,82 s vid 38:40.
- Servern läste 14,01 MiB för att hämta svensk text direkt vid 29 minuter.
  Rätt text kontrollerades även vid 0, 12, 15 och 32 minuter.

Under hela timmen skickade den lokala HTTP-källan 11,80 GB till FFmpeg,
inklusive upprepade läsningar och avbruten läsning i förväg. Det här
provet går direkt mot testfilen. Kinoras läsare för RD+ och BitTorrent
ingår i [separata prov](#källbyte-och-återupptagning-vid-29-minuter).

Vid [42:08](V3_1_3_2_VALIDATION.sv.md#en-timme-på-tidslinjen) tog
ljud och bild tillsammans 1,22 s och undertexten 0,89 s. En separat
avkodning efter provet tog 759 ms för 96 videobilder och 631 ms för
188 ljudramar. Båda tiderna omfattar en egen start av FFmpeg.

```sh
cargo test --locked -p kinora-server --lib server_episode -- --ignored --nocapture
```

### Byte från Cast till Linux

I [skärmbytet](../scripts/test-screen-transfer.py) började mottagaren
vid 12 minuter. Efter fem sekunders avbrott hämtade den bilden och
texten vid 29 minuter. Ett sent svar fick tidigare Kinora att starta om
från 12:00 trots att den nya scenen var på väg. Detta gick att upprepa
i ett [eget regressionstest](../crates/kinora-cast/src/protocol/receiver_tests.rs).

Kinora väntar nu på att mottagaren ska bekräfta att positionen stått
stilla i åtta sekunder. En förlorad anslutning har en egen tidsgräns.
Med ändringen klarade två konton tre skärmbyten var. De sex skärmbytena
gick igenom i både utvecklingsbygget och serverprogrammet från den
ombyggda Docker-avbilden. En lokal API-klient ersatte telefonen.
Linuxspelaren öppnade en annan kopia vid 29:00 och
behöll engelskt ljud och svensk text även när nästa fil hade franskt
ljud först. Den gamla Cast-adressen gav HTTP 404. Historiken hölls isär.

I två andra prov fortsatte mottagaren att rapportera ett spelstopp.
Kinora bytte då till omkodad video vid den senast bekräftade positionen,
4,61 sekunder in i H.264-klippet och 4,27 sekunder in i HEVC-klippet.
När mottagaren i ett tredje prov avvisade H.264 direkt vid starten
gick servern över till omkodning från början. Vid båda proven med kö
startade nästa avsnitt med engelskt ljud, svensk text och rätt fördröjning.

Följ [anvisningarna för skärmbyte](V3_VALIDATION.sv.md#vad-de-automatiska-proven-mäter)
utan `--android` för den lokala varianten. Prova även försenade svar,
stopp och avvisad start.

```sh
cargo test --locked -p kinora-cast --lib delayed_status_during_buffering
python3 scripts/test-owned-cast.py target/debug/kinora-server "$LAN_IP" --copy h264 --stall --seconds 12
python3 scripts/test-owned-cast.py target/debug/kinora-server "$LAN_IP" --queue --copy hevc --stall
python3 scripts/test-owned-cast.py target/debug/kinora-server "$LAN_IP" --queue --copy h264 --reject
```

### Omkodning i appen och på servern

Vi körde [jämförelsen med samma tio sekunder långa klipp](V2_VALIDATION.sv.md#kör-om-jämförelsen)
tre gånger. Bandbredden i modellen ändrades från 10 till 2 Mbit/s och
tillbaka. Tabellen visar medianen till det första färdiga och överförda
segmentet, mängden video och ljud för hela klippet samt simulerad stopptid.

| Omkodning | Första segment | Hela klippet | Spelstopp |
| --- | ---: | ---: | ---: |
| Server 720p → 480p → 720p | 1,154 s | 448 944 byte | 0 s |
| App 720p | 1,281 s | 1 328 408 byte | 0 s |

Serverns första segment var fyra sekunder långt och appens två sekunder.
I bildjämförelsen efter sista körningen var likheten med originalet
(SSIM) 0,999, 0,966 och 0,999 för serverns tre segment. Appens hela
klipp fick 0,999. Vid 480p minskade datamängden och en del bilddetaljer
försvann. Det korta provet säger lite om komplexa scener.

## v3.7 · drift och behörigheter

- Logga in som administratör. Kontrollera aktiva inloggningar, belastning,
  serverns minnesanvändning och överförda svar. Ändra en roll och kontrollera
  att den gamla inloggningen upphör.
- Testa en kodare innan du väljer den. CPU-kodning provades med FFmpeg.
  En otillgänglig QSV-, NVENC- eller VA-API-enhet ska ge ett tydligt fel och
  lämna den tidigare kodaren vald.
- Testa schemalagd och manuell säkerhetskopiering i en tom datakatalog.
  En kopia ska klara SQLite-kontrollen och sakna aktiva inloggningstoken.
  Prova återställning i en separat katalog. Instruktioner finns i
  [serverguiden](LINUX_SERVER.md#open-the-dashboard-and-protect-your-library).
- För automatisk uppdatering på Debian amd64 krävs ett aktivt val.
  Uppdaterarens test använder lokala utgåvor och kontrollerar version,
  filnamn, kontrollsummor och ordningen mellan kopiering och installation.
- RD+ har två separata val för förnyelse och nästa avsnitt. Båda måste vara
  tillåtna på servern och väljas när Cast startas. Testa förnyelse av rätt
  fil, ett tvetydigt avsnitt, utloggning, utgången behörighet och manuellt
  återkallande. Svaren kommer från lokala testtjänster.

```sh
python3 scripts/test-server-update.py
cargo test --locked -p kinora-server --lib cast::owned::rd
python3 scripts/test-rd-https.py target/debug/kinora-server "$LAN_IP"
```

HTTPS-provet använder nginx och ett tillfälligt certifikat. Inga
kontouppgifter till Real-Debrid behövs.

### Docker och Compose

Följ [installationsguiden](LINUX_SERVER.md#docker-and-compose-on-linux)
med ett tomt testbibliotek. BuildKit kontrollerade Dockerfilen utan
varningar. I källsteget fanns 199 versionshanterade filer. Inga
signeringsnycklar, Androidbyggen eller personliga inställningar ingick.
I testnätet krävde HTTPS-proxyn att Cargo fick tillgång till datorns
betrodda rotcertifikat under kompileringen. Den färdiga avbilden hade
samma certifikatsamling som den ursprungliga körmiljön.

Servern byggdes från källkod på Linux för amd64. Compose-provet använde
separata volymer utan publicerade nätverksportar. Servern kördes som
användare 10001 med skrivskyddat rotfilsystem och skrivskyddad mediemapp.
Hälsokontrollen svarade, spelarfilerna överensstämde med källkoden och
två säkerhetskopior skapades. Testkontot gick att läsa efter omstart.
Serverprogrammet från avbilden klarade också uppgraderingsprovet från
v3.2.0 och samtliga webbprov med Chromium när det kördes på Linuxvärden.
I behållaren ingick FFmpeg 7.1.6. Värden använde FFmpeg 7.1.5.

### Källbyte och återupptagning vid 29 minuter

Använd [testfilen från Cast-provet](#förbered-testfilen-en-gång).

```sh
python3 scripts/check-stream-clock.py
cargo test --locked -p kinora-torrent --lib one_peer_episode -- --ignored --nocapture
```

En lokal HTTPS-server lät den första länken gå ut efter kontrollen.
Spelaren fick en ny länk och FFmpeg läste rätt scen vid 29 minuter.
Provet kontrollerade även bild, ljud och svensk text. I ett separat
prov levererade en ensam lokal fildelare samma film över BitTorrent.
FFmpeg fick fram en bild vid 29 minuter och läste till slutet av
filmen med svensk text vid rätt tid.

I [jämförelsen av läsare](../scripts/check-stream-clock.py) hämtades tolv
angränsande segment om fyra sekunder från samma lokala HTTPS-källa.

| Läsare | HTTPS-svar | Skrivet från testservern |
| --- | ---: | ---: |
| Spelaren | 34 | 169,20 MiB |
| Serverns Cast-läsare | 6 | 21,20 MiB |

Detta är en körning med båda läsarna. Mängden omfattar även läsning
i förväg som avbröts. Värdena beror på nät och buffertar och anger
ingen förväntad hastighet hos en extern leverantör.

## v3.8 · Android TV och Google TV

```sh
python3 scripts/test-tv.py --chromium /usr/bin/chromium
CHROMIUM=/usr/bin/chromium cargo test --locked -p kinora-cast browser_remote -- --ignored
```

Kontrollera att det går att passera en sökruta med piltangenterna utan att
öppna tangentbordet. Bekräfta sökning med OK. Prova att öppna och stänga
sidomenyn och återgå till samma affisch. Kontrollera att OK går till ett
synligt intro eller en synlig knapp för eftertexter. Tv-gränssnittet
provades vid 720p och 1080p med simulerade systemsvar.

Mobilprovet öppnar en riktig webbläsare mot en lokal fjärrkontroll.
Kontrollera att inbjudan försvinner ur adressfältet, att tv:n först måste
godkänna koden och att knapparna slutar fungera efter frånkoppling.
Använd endast ett betrott hemnät för fjärrkontrollen. Den använder HTTP.

Testklipp med 23,976 bilder per sekund och olika färgformat används för
besluten om bild och ljud. Röstigenkänning, Watch Next, faktisk HDR-växling
och kanalutmatning beror på tv:ns system, behörigheter och anslutningar.

Det osignerade Androidbygget för ARM64 omfattade mobil och tv, med
lägsta API-nivå 26 och målnivå 36. APK-filen klarade CRC-kontrollen och
`zipalign -c -P 16 4`. Vi kontrollerade båda startlägena,
18 ARM64-bibliotek inklusive mpv och FFmpeg samt de inbyggda funktionerna
för fjärrkontroll, Watch Next, upplåsning, Trakt och AniList. Filerna i
gränssnittets byggkatalog för Android var identiska med dem som
`npm run build` genererade i utvecklingsgrenen. Vid ombygget med
Cast-korrigeringen ändrades endast `libkinora_app.so` av de 18 biblioteken.
Gradle varnade för äldre bygggränssnitt som behöver ses över inför
Gradle 10. Ingen APK signerades eller installerades på en fysisk enhet.

## v3.9 · profiler och gemensamt tittande

- **Profil**. Välj en PIN-kod, starta om och försök läsa biblioteket före
  upplåsning. Fel kod ska nekas. Rätt kod öppnar profilen. Byt profil och
  kontrollera att rekommendationerna följer den aktiva profilen. PIN-koden
  låser appens gränssnitt och kommandon. Filerna skyddas av operativsystemet.
- **Trakt och AniList**. Lokala testsvar täcker anslutning, avgränsning till
  en film eller säsong och användarens godkännande före överföring.
  En påbörjad titel med sparad position får inte skrivas över av misstag.
  Inga personliga konton användes.
- **Webbspelare**. Två inloggade tittare i olika webbläsarsessioner ser
  samma film. En kopierad medieadress räcker inte för att hämta den.
  Värden spelar, pausar och hoppar till 21 sekunder. Vid ljudbyte dröjer
  spellistan två sekunder. Gästens spelare ska stå kvar på samma scen.
  Första konverterade segmentet börjar vid 20 sekunder. Provet kontrollerar
  inbäddad svensk text, en engelsk SRT-fil och hopp bakåt till 5 sekunder.
  När rummet stängs kan gästen fortsätta från sin egen sparade position.

```sh
cargo test --locked -p kinora --lib profiles
cargo test --locked -p kinora-db --lib watch_lists
cargo test --locked -p kinora-network --lib tracking
python3 scripts/test-server-web.py target/debug/kinora-server --chromium /usr/bin/chromium --axe
```

Med `--axe` använder provet axe-core från `npm ci`. Alla elva kontroller
gick igenom i Chromium, inklusive inloggning på svenska och engelska,
webbspelare, gemensamt tittande, administration och RD+-behörigheter.
Provet kontrollerar också att filmkortets tillgängliga namn innehåller
titel, speltid och sparad position. Det mäter ingen faktisk uppläsning.

Kör [profilprovet](../e2e/profile.mjs) med en tom, tillfällig
`KINORA_DATA_DIR` under en testkatalog. Kör först med argumenten
`create <testkatalog>` och sedan `open <testkatalog>` i en ny appstart
via tauri-driver. Ange `KINORA_DATA_DIR=<testkatalog>/data` båda gångerna.
Provet sätter och tar sedan bort en tillfällig kod.

### Undertext över en långsam nätverksdelning

Webbspelaren hämtar inbäddade undertexter i 16 sekunder långa delar.
Kontrollera att rätt text visas direkt vid ett hopp till 29 minuter.
En replik som fortsätter in i nästa del ska visas en gång. Prova även
att hoppa tillbaka till början och byta till en separat SRT-fil.

Med [testfilen från Cast-provet](#förbered-testfilen-en-gång) på
346 202 276 byte hann den tidigare metoden läsa 60 489 728 byte på
20 sekunder innan tiden gick ut.
Med läsning från den valda scenen visades rätt svensk replik efter
3 548 202 byte på 6,36 sekunder. Båda proven använde en lokal HTTP-källa
med en övre gräns på 4 MiB/s. Simuleringarna använde olika HTTP-servrar.
Mätningen gäller serverns läsning av indata. Den omfattar inte tiden
för att starta en tv eller ansluta till en Chromecast.

```sh
cargo test --locked -p kinora-server --lib browser_captions_at_29_minutes -- --ignored --nocapture
```
