# Kinora 4.1.5 · Reseläge och sökning med fjärrkontroll

[Reseläge](USER_GUIDE.sv.md#reseläge) · [Hitta något att se](USER_GUIDE.sv.md#hitta-något-att-se) · [Föregående etapp](V4_1_4_VALIDATION.sv.md)

Version 4.1.5 samlar etapperna 4.6 och 4.7 i färdplanen. Den kräver ingen
ny plattform. Migrering 0025 märker alla befintliga nedladdningar som
manuella. Bibliotekets och serverns nya sökparameter `includeSeries`
är valfri. Äldre servrar kan fortfarande söka på avsnittets egen titel.

## Vad testerna kontrollerar

- En simulerad leverantör lämnar flera källor per avsnitt. Kön väljer rätt
  avsnitt, avvisar tidsbegränsade länkar, sparar spårval, hoppar över
  befintliga kopior och fyller på igen när ett avsnitt är sett. En olöst
  synkkonflikt stoppar påfyllningen för serien.
- Ett separat test skapar tre lokala MKV-kopior med engelskt ljud och
  svensk SubRip-text. Det stänger databasen, öppnar den igen och startar
  nedladdningstjänsten på nytt. Varje kopia öppnas med mpv och måste ge en
  första bild och valda spår. Originaladresserna har domänen `.invalid`.
  En skadad fil ska underkännas. Kontroll av första bilden kan inte
  upptäcka alla skador senare i en fil.
- Testerna täcker otillräckligt utrymme med simulerade byteantal, avbrutna
  HTTP-svar, återupptagning från rätt byte och pauser vid tappad wifi.
  Manuell hämtning och annan profils hämtning ska överleva städning.
  Två offlinepositioner måste kunna jämföras och konflikten avgöras explicit.
- Sökningen testar separata ljud- och textspår, svenskt kommentarspår,
  okända språk, exakt 45 minuter och avkodargränser. Två filer kan inte
  tillsammans uppfylla ett filter. Filmens IMDb-id respektive seriens
  IMDb-id, säsong och avsnitt kopplar samman versioner från olika källor.
- Ett simulerat tv-gränssnitt testar inaktivt sökfält, sparade filter,
  versionsval, uppspelningskommando och återgång med samma fokus och
  rulläge. Tid och bild testas separat vid upprepad spolning.

## Kör om testerna

Kör från projektroten med FFmpeg, libmpv och projektets byggberoenden.

```sh
npm run build
npm test -- --maxWorkers=2
cargo test --locked -p kinora-db --test search
cargo test --locked -p kinora-server --test api -- --test-threads=2
cargo test --locked -p kinora-server --lib -- --test-threads=2
cargo test --locked -p kinora -p kinora-db -p kinora-playback -p kinora-torrent --features tauri/custom-protocol --lib -- --test-threads=2
cargo test --locked -p kinora-playback --test mpv_playback -- --test-threads=1
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

## Resultat i utvecklingsmiljön

674 gränssnitts- och logiktester samt 249 Rust-tester gick igenom.
I Rust-siffran ingår två separat körda tester med genererad video,
`continue_on_linux` vid 29 minuter med engelskt ljud och svensk text samt
`one_peer_episode` med en lokal torrentkälla. Fem övriga specialtester
kördes inte (tre Cast-scenarier, RD+ via HTTPS och hämtning av ett
publicerat Linuxpaket). Produktionsbygget av webbgränssnittet gick igenom
med Vites varning om paketstorlek. Clippy gick igenom för arbetsytan och
Android ARM64. Android-koden kompilerades även med Kotlin-kompilatorn.
Ingen fysisk Android TV eller mobil användes.

## Frivillig kontroll på egna enheter

1. Välj en serie med minst tre kommande avsnitt som har svensk text. Välj
   svenska i textlistan och aktivera automatisk kö för tre avsnitt.
   Hämta även en film manuellt. Kontrollera storlek och spår i Reseläge.
2. Avbryt en hämtning och starta om appen. Återuppta den och kontrollera
   alla kopior. Aktivera flygplansläge, stäng appen och öppna den igen.
   Spela varje kopia från Nedladdningar och kontrollera svensk text.
3. Slå på städning, spela ett reseavsnitt till slut och anslut till nätet.
   Kontrollera påfyllning, historik och att den manuella filmen är kvar.
   Prova med en annan position på en andra enhet om synk är aktiverad.
4. På Android TV, gå med pilarna förbi sökrutan. Aktivera sökningen med OK,
   sök på serien, spara filtret Svenskt tal och välj version. Spola,
   gå tillbaka och kontrollera kortets position och fokus. Jämför med en
   fil som har svensk text och enbart engelskt ljud.
