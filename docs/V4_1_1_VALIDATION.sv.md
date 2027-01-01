# Kinora 4.1.1 · Chromecast genom ett helt avsnitt

[Användarguide](USER_GUIDE.sv.md) · [Cast-protokoll och verktyg](CAST.md)

## Vad som provats

Mottagaren i testerna är en lokal simulator med Cast V2 över TLS.
FFmpeg producerar och avkodar riktig video. Testfilen är en syntetisk
61-minuters klocka i 720p med två ljudspår och två textspår. Resultaten
gäller den här testmiljön. De omfattar varken en fysisk Chromecast, Androids
MediaCodec i drift eller en extern RD+-tjänst.

| Prov | Resultat |
| --- | --- |
| Start från enheten | Alla 12 kombinationer av 00:00, 12:00 och 29:00, paus eller uppspelning, ompackning eller konvertering till 720p gav rätt första bild och svensk text. Den lokala tiden från sessionsstart till avkodad bild var 0,83–1,68 sekunder. |
| Start via servern | Rätt första bild vid alla tre positionerna i både hög och låg kvalitet. Svenska textmarkörer kontrollerades vid varje start. Ett separat protokollprov kontrollerade paus och uppspelning vid samma tre positioner. |
| Styrning | När TLS bröts vid 01:00 och 42:08 anslöt Kinora till samma video utan en ny LOAD. En tappad pausbekräftelse vid byte fick bara leda till fortsatt byte om samma video verkligen var pausad. |
| Avbruten video | Mottagarens nollställda buffringstid ersatte inte senast bekräftad scen. Efter ett mediefel behölls scen, text och paus. Ett upprepat fel stoppade nya försök. |
| Lång paus | Två minuters verklig paus vid 58:00, återanslutning och fortsatt hämtning till den svenska texten vid 60:00. |
| En timme från enheten | Över 1 800 videodelar med tillhörande text. Efter fem sekunders avbrott vid 01:00, 29:00 och 42:08 gav en ny klient samma videodata. Vid 29:00 avkodades scenen och texten på nytt på 0,78 sekunder efter avbrottet. |

Serverprovet kördes på 14 minuter och täckte en timmes video. Alla 900
fyrasekundersdelar och 12 kvalitetsbyten gick igenom. Nätmodellen växlade
mellan 10 och 2 Mbit/s, med högst 24 sekunders buffert och fem sekunders
avbrott vid 01:00, 29:00 och 42:08. Alla omhämtade videodelar var identiska.
Beräknad tid med tom buffert var **0,00 sekunder**. Vid 42:08 kunde FFmpeg
avkoda både video och ljud. Den längsta produktionstiden för en videodel
med ljud var 1,98 sekunder och för en textdel 1,04 sekunder.

Bildmarkörerna finns bara inom 0,75 sekunder från respektive position.
Starttiden i tabellen mäter väntetid och är skild från avvikelsen i
filmposition. Videon, styrningen och nätavbrotten provas i separata
tester. För timprovet från enheten höjdes FFmpegs lästakt i testmiljön
till 16× med 24× för att komma ikapp. Det påverkar hur snabbt filen
läses i provet. Appens vanliga lästakt används i paustestet.

## Kör om proverna

Använd Linux med Rust, OpenSSL, FFmpeg med libx264 och drawtext samt
projektets byggberoenden. Kör från projektroten. Använd ett nytt filnamn
för klockan. Kommandona nedan använder ordinarie lästakt även för timprovet.

```sh
export KINORA_CAST_CLOCK="$PWD/clock-720.mkv"
sh scripts/cast-clock.sh "$KINORA_CAST_CLOCK" --720p
cargo test --locked -p kinora-cast -p kinora-server --lib
cargo test --locked -p kinora-cast --lib cast_scene_matrix -- --ignored --nocapture
cargo test --locked -p kinora-cast --lib cast_pause_and_sparse_subtitles -- --ignored --nocapture
cargo test --locked -p kinora-cast --lib sender_episode -- --ignored --nocapture
cargo test --locked -p kinora-server --lib server_scene_matrix -- --ignored --nocapture
cargo test --locked -p kinora-server --lib server_episode -- --ignored --nocapture
```

## Frivillig kontroll på en egen tv

1. Välj ett ljudspår och svensk text. Öppna Cast och kontrollera att
   planen stämmer med dina val. Prova både från enheten och via servern.
2. Börja vid 00:00, 12:00 och 29:00, både pausat och spelande. Kontrollera
   att rätt scen syns inom en sekund från vald position utan en glimt av
   filmens början. En pausad bild ska stanna tills du väljer Spela.
3. Prova ett kort avbrott i telefonens wifi vid 01:00 och 42:08. Vid
   serveruppspelning kan filmen fortsätta medan fjärrkontrollen återansluter.
   Kontrollera att filmen aldrig börjar om och att rätt språk är kvar.
4. Pausa i två minuter och byt kvalitet under enhetens uppspelning.
   Kontrollera att samma scen och paus finns kvar. Fortsätt till slutet.
5. Öppna Cast på nytt och kontrollera det sparade valet för just den tv:n.
   Välj **Automatisk** för att åsidosätta valet eller **Återställ sparade
   tv-val** för att rensa alla val i profilen.
6. Om kontakten försvinner helt ska mobilen förbli pausad. Kontrollera
   att tv:n har stannat innan du väljer **Fortsätt på den här enheten**.
