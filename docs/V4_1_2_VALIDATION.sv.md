# Kinora 4.1.2 · Källor i Strömmar

[Användarguide](USER_GUIDE.sv.md) · [Källval och återupptagning](V3_1_3_2_VALIDATION.sv.md)

## Automatiska prov

Testerna använder lokala HTTP-svar, en syntetisk torrent och simulerade
tillägg. De kräver inget Real-Debrid-konto och inga externa fildelare.
I slutkörningen godkändes 641 gränssnittstester och 209 Rust-tester
för nätverk, torrentklient, server och app. Även bygget och Clippy för
dator och Android ARM64 gick igenom. Särskilda tester som kräver egna
testfiler ingick inte i de ordinarie Rust-sviterna.

| Fall | Kontroll |
| --- | --- |
| Överföring 51 | De första 50 överföringarna har en annan hash. På sida två hittas överföring 51. Bara rätt vald fil med en egen länk godtas. Inget konto ändras. |
| Avgränsning | Högst tre sidor med 50 poster, 250 ms mellan sidorna och högst fyra olika matchande överföringar i detalj. Avbrott under väntan stoppar nästa anrop. |
| Utgången länk | Uppslag av en ny länk vid sökning i videon bevarar byteintervallet. Vid annan fil stoppas försöket. Gränssnittet kan välja en annan källa för samma avsnitt vid 29:00. |
| Åtkomst och anropsgräns | HTTP 403 stoppar sökningen. Vid 429 väntar klienten enligt Retry-After innan nya REST-anrop tillåts. Ett nytt försök under väntetiden ger ett fel direkt. |
| Saknad del vid 29:00 | Testfilen är 16 MiB med 64 KiB per del. En del mitt i filen har fel innehåll. Klienten rapporterar 31 av 32 klara trots att filen har rätt längd. Med okänd hastighet visas ingen tid. |
| Källbyte | Status för den gamla uppspelningen upphör när länken stängs. En försenad hämtning av cachestatus får inte markera nästa avsnitt som tillgängligt. En fråga om torrentstatus kan inte starta en svärm. |
| Långsamt tillägg | Jämför tiden till den första RD+-träffen med en snabb leverantör ensam och med ytterligare en som väntar tills den avbryts. Skillnaden måste vara under 500 ms. Snabbstart väntar högst 300 ms extra på en bättre matchning när det redan finns ett användbart alternativ. |

Den uppskattade väntetiden baseras på hela saknade delar i ett fönster på
upp till 2 MiB. För flera filer i samma torrent tar Kinora hänsyn till
filens start i torrenten. När spelaren söker i videon använder Kinora
den begärda positionen i stället för uppskattningen. Tiden för avkodning, sökning efter deltagare
och framtida ändringar i hastighet ingår inte.

## Kör om testerna

Kör från projektroten med projektets byggberoenden installerade.

```sh
cargo test --locked -p kinora-network -p kinora-server -p kinora-torrent --lib -- --test-threads=2
npm run build
cargo test --locked -p kinora --features tauri/custom-protocol --lib -- --test-threads=2
npm test -- --maxWorkers=2
```

## Frivillig kontroll i appen

1. Öppna en titel i Strömmar med flera källor. Kontrollera skillnaden mellan
   uppgifter från ett tillägg, ett uppskattat format och aktiv uppspelning.
2. Välj ett avsnitt och byt direkt till ett annat. Källor och sena svar
   ska höra till det valda avsnittet.
3. Öppna en egen torrent med sparad position. Om videon buffrar, kontrollera
   delarna vid scenen. Välj en annan källa och kontrollera att den sparade
   tiden följer med.
