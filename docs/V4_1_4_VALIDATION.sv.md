# Kinora 4.1.4 · Fortsätt direkt på en annan enhet

[Användarguide](USER_GUIDE.sv.md#fortsätt-på-en-annan-skärm) · [Scen och spår vid filbyte](V4_1_3_VALIDATION.sv.md)

Det här är etapp 4.5 i färdplanen. Den bygger vidare på 4.1.3.

## Vad händer vid ett byte?

En ledig app i förgrunden frågar Kinora Server efter förfrågningar ungefär
var femte sekund. Servern visar bara lediga enheter på samma konto. För
Strömmar behöver båda profilerna ha valt det kontot för synkronisering.
En inaktiv enhet försvinner ur listan inom 18 sekunder.

Mottagaren godkänner och väljer en källa med egna behörigheter. Kinora
väntar på en avkodad bild, kontrollerar utgåvemarkörer och speltid samt
matchar språk och roller mot lokala spår. Först därefter pausar avsändaren
och läser av tiden igen. Mottagaren måste ligga inom en sekund från den
tiden och få ett engångstillstånd innan uppspelningen får fortsätta.
En avbruten förberedelse ska inte skapa historik på mottagaren.

Begäran finns bara i serverns minne. Den gäller i 90 sekunder. När den
slutliga positionen bekräftats finns 20 sekunder för att ta över. Vid en
bekräftad avbokning återgår avsändaren till det tidigare pausläget. Om
svaret försvinner efter att tiden skickats och avbokningen inte kan
bekräftas förblir avsändaren pausad.

## Automatiska prov

| Prov | Kontroller |
| --- | --- |
| Kinora Server över HTTP | Två inloggningar på samma konto, 20 byten per riktning med simulerade Android- och Linux-klienter, sedan Android TV. En annan användare kan varken se enheterna eller läsa förfrågan. |
| Fel och avbrott | Fel avsändare, för tidigt eller upprepat övertagande, avbokning, gamla anrop, förlorad bekräftelse och förfallna tidsgränser. Servern avvisar privata länkar, filnamn och nyckelfält. |
| Appens styrning | 40 simulerade överlämningar med spelande och pausade avsnitt, ändrad position under förberedelsen, nya spårnummer, två textspår och fördröjningar. Kontroll att spelarna aldrig spelar samtidigt i simuleringen. |
| Källor och profiler | Rätt server och avsnitt, egen nedladdning, simulerat lokalt tillägg med både rätt och fel avsnitt, saknat språk, annan utgåva, PIN-lås, nekad förfrågan och manuell väg på en äldre server utan stöd. |
| Två libmpv-spelare på Linux | 40 växlingar med en genererad film. Den nya spelaren söker pausad. Avvikelsen vid uppspelningsstart får vara högst en sekund. Den gamla spelaren kontrolleras pausad både före och efter starten. |
| Lång tidslinje | Ett separat Linuxprov öppnar vid 29:00 med engelskt ljud och svensk text. Båda följer med till nästa testfil där spåren har andra nummer. |

I 4.1.4 gick 662 gränssnitts- och logiktester samt 218 ordinarie Rust-tester
igenom. Det extra Linuxprovet vid 29:00 gick också igenom. Fem separata
prov för GitHub, Real-Debrid och Cast var markerade som överhoppade och
ingick inte. Produktionsbygget av gränssnittet lyckades med en varning
från Vite om en JavaScript-fil över 500 kB efter minifiering.

## Kör om de ordinarie testerna

Kör från projektroten med projektets byggberoenden, FFmpeg och libmpv installerade.

```sh
npm run build
npm test -- --maxWorkers=2
cargo test --locked -p kinora-server --test api -- --test-threads=2
cargo test --locked -p kinora-server -p kinora -p kinora-db -p kinora-playback --features tauri/custom-protocol --lib -- --test-threads=2
cargo test --locked -p kinora-playback --test mpv_playback -- --test-threads=1
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

Android ARM64 kontrollerades också med Clippy och Android NDK. Det separata
provet `continue_on_linux` kräver två genererade testfiler. Sätt
`KINORA_RESUME_FILE` till filmen med minst 30 minuters speltid och
`KINORA_NEXT_FILE` till en fil med omnumrerade spår.

```sh
KINORA_AUDIO=eng KINORA_SUBTITLE=swe KINORA_POSITION_MS=1740000 \
  cargo test --locked -p kinora-playback --test mpv_playback continue_on_linux -- --ignored
```

## Frivillig kontroll på egna enheter

1. Öppna samma serverkonto på två enheter. Slå på synkronisering av Strömmar i båda profilerna. Välj olika skärmnamn.
2. Starta ett avsnitt med engelskt ljud och svensk text vid 29:00. Välj mottagare och låt avsnittet gå några sekunder innan du godkänner. Jämför sista tiden på avsändaren med första tiden på mottagaren.
3. Byt tillbaka medan filmen är pausad. Kontrollera att filmen står still tills du trycker på Spela. Prova också att avböja med tv-fjärrkontrollen.
4. Avbryt under förberedelsen. Kontrollera att avsnittet fortsätter på ursprungsenheten. Prova sedan med en låst profil eller mottagning avstängd.

## Begränsningar

Android och Android TV har simulerats. Spelarproven kördes på Linux utan
fysisk ljud- och bildutgång. En felmärkt fil med samma längd och samma
utgåvemarkörer kan vara svår att upptäcka. Vid okända språk, saknad
behörighet eller annan utgåva kan du skicka bara positionen och välja
källa manuellt. Direktbytet startar ingen ny lokal torrent. Cast använder
fortfarande det manuella bytet.
