# Kinora 4.1.3 · Scen och spår vid filbyte

[Användarguide](USER_GUIDE.sv.md) · [Källor i Strömmar](V4_1_2_VALIDATION.sv.md)

Det här är etappen som kallades 4.4 i färdplanen. Den bygger vidare på 4.1.2.

## Automatiska prov

| Fall | Kontroll |
| --- | --- |
| Bytt fil vid 29:00 | mpv läser spåren i den nya filen. Rätt undertext väljs även när den har ett annat nummer. |
| Svensk dubbning | Spår med samma språk särskiljs med titel, roll och markering för syntolkning. Ett kommentarspår väljs inte som vanligt ljud. |
| Undantag | Ett avsnitt kan använda tvingad text eller avstängd text, eget ljud och egna fördröjningar. Vid nästa avsnitt används seriens val igen. |
| Saknat spår | Spelaren väntar på ett val om en begärd textvariant saknas. Engångsvalet skriver inte om seriens standard. |
| Okänt språk | Spelaren hämtar prov först på begäran. FFmpeg läser en separat bild, kort ljud eller text ur en genererad MKV. Ett lokalt HTTP-test kontrollerar även scenbilder via byteintervall. |
| Annan utgåva | Spelaren väntar vid ändrad utgåva, även när längden är densamma. Avbryt startar ingen ny historik. Ett gammalt svar kan inte bekräfta en senare fil. |
| Kapitel | En fil med två kapitel och en kontrollpunkt med tre kapitel utlöser en fråga trots lika speltid. Skillnader på högst fem sekunder per kapitel tolereras. |
| Fel avsnitt | Motstridiga nummer i titel, filnamn eller avkodad URL och flerdelade avsnitt filtreras vid automatiskt val. En torrent som returnerar fel avsnitt släpps före uppspelning. |
| Äldre data | Säkerhetskopior från äldre scheman läses utan kapiteldata. Nya kontrollpunkter sparar utgåvemarkörer och kapitelstarter tillsammans med tiden. Kapitelnamn sparas inte i jämförelsedatan. |

Alla 651 gränssnitts- och logiktester gick igenom, liksom produktionsbygget
av gränssnittet och Clippy för dator och Android ARM64. Vite varnade för
en JavaScript-fil över 500 kB efter minifiering.

I de ordinarie Rust-sviterna gick 183 tester igenom. Två extra prov
med genererade videor gick också igenom. Linuxspelaren fortsatte vid
29:00 med engelskt ljud och svensk text och behöll båda i nästa fil med
omnumrerade spår. Torrentprovet med en lokal fildelare kontrollerade
bilden och texten vid 29:00. Proven för uppdatering från GitHub och
överlämning via Real-Debrid ingick inte.

## Kör om testerna

Kör från projektroten med projektets byggberoenden, FFmpeg och libmpv installerade.

```sh
npm run build
npm test -- --maxWorkers=2
cargo test --locked -p kinora --features tauri/custom-protocol -p kinora-torrent -p kinora-db -p kinora-playback --lib -- --test-threads=2
cargo test --locked -p kinora-playback --test mpv_playback -- --test-threads=1
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

## Frivillig kontroll i appen

1. Välj engelskt ljud och svensk text i en serie. Slå på avsnittsundantaget i nästa avsnitt, byt ljud, stäng av text och justera ljudfördröjningen. Öppna avsnittet igen och gå sedan vidare till nästa.
2. Välj en annan fil för samma avsnitt med ändrade spårnummer. Om två spår saknar språk, jämför dem innan du väljer. Kontrollera att provet inte byter det aktiva spåret.
3. Byt till en längre utgåva av en film. Förhandsvisa scenen, justera tiden och avbryt. Öppna originalfilen och kontrollera att den gamla tiden finns kvar. Upprepa och bekräfta den nya tiden.

## Begränsningar

Utgåvor och avsnitt identifieras från tillgängliga uppgifter. Felmärkta filer
utan motstridiga kännetecken kan inte upptäckas säkert. Om källan inte
tillåter en extra läsning kan du fortfarande justera tiden manuellt.
Spårprov gäller inbäddade spår i den lokala spelaren. Bilder och ljudprov
bearbetas i minnet. Avsnittsundantag stannar i profilen på enheten.
