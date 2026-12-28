# Kinora – färdplan för v2.0 till v3.0

[English roadmap and implementation history](ROADMAP.md)

Kinora v2.0 ska spela rätt avsnitt från rätt sekund och behålla det valda språket. I v3.0 ska du kunna börja på mobilen, fortsätta på tv:n och senare öppna samma scen på datorn. Versionsstegen nedan anger en möjlig ordning. Inga datum är satta.

## Först kommer Chromecast

[Ändringarna för v1.9.3](https://github.com/felixarvid2/Kinora/pull/54) är mergade. Kinora söker upp den sparade scenen och behåller positionen vid buffring. [Testerna med avkodad bild och en simulerad mottagare](https://github.com/felixarvid2/Kinora/actions/runs/52162911218/job/161299799508) har gått igenom på Linux.

Alla krav i färdplanen kan verifieras med programvara, emulatorer eller virtuella maskiner. Tester med fysisk utrustning är frivilliga och påverkar inte beslutet att släppa en version.

Testa [samma film](docs/CAST.md#local-startup-and-interruption-tests-for-20) från början, vid 12 minuter och vid 29 minuter med en simulerad Cast-mottagare. Prova både pausad och pågående uppspelning. Kontrollera bild, ljud och undertexter. Testa även en sökbar HTTPS-fil, en tillgänglig RD+-källa och en torrent med kontrollerad tillgång till fildelare.

## v2.0 · Pålitlig uppspelning

### En film ska gå att fortsätta även när länken har ändrats

Koppla titel, utgåva, säsong och avsnitt till samma historikpost för biblioteket, Strömmar och nedladdningar. Kontrollera att en ersättningsfil verkligen innehåller rätt avsnitt. Vid en annan klippning ska Kinora visa skillnaden i längd och föreslå en startpunkt som går att ändra.

### Begriplig väntan och snabb återhämtning

Utöka de lokala startmätningarna så att det syns om väntan uppstår vid hämtningen, omkodningen eller i tv:n. Visa en konkret åtgärd som hjälper i det läget. Om en RD+-träff har gått ut ska Kinora erbjuda en ny verifierad källa. Börja bara dela torrentdata när användaren valt det.

### Ljud och undertexter som följer med

Behåll språk, variant och tidsförskjutning vid källbyte och övergång till nästa avsnitt. Skilj vanlig dialogtext från text för hörselskadade och spår som bara översätter vissa repliker. Om rätt ljudspår saknas ska Kinora visa vilka språk som finns innan den väljer en annan dubbning.

### Föreslagna krav före stabil v2.0

Se [lokala testresultat och återstående kontroller](docs/V2_VALIDATION.sv.md).

- **Rätt bild** — Den första avkodade bilden ska ligga inom en sekund från den sparade positionen. Ingen provkörning får börja vid filmens start och sedan hoppa fram.

- **Starttid** — På samma testnät med en tillgänglig källa ska minst 19 av 20 försök ge bild inom fem sekunder för kompatibel H.264 och tio sekunder vid omkodning till 720p. Mät från att Kinora börjar ansluta tills testmottagaren har avkodat första bilden. Redovisa start från början och återupptagning separat.

- **Uthållighet** — Prova två minuters paus, ett kort nätavbrott och en längre lucka mellan undertexterna i de lokala testerna. Kontrollera att rätt text kommer tillbaka.

- **Uppdatering** — Uppgradera ett befintligt bibliotek på Android, Linux och Windows. Emulatorer och virtuella maskiner räcker. Kontrollera sparade serier, historik, externa undertexter och återställning från säkerhetskopia. Testa Flatpak i en Wayland-session och installationspaketet för Linux separat.

Testmålen gäller den kontrollerade miljön. För en torrent utan tillräckligt många tillgängliga delar mäts i stället hur snart användaren kan välja en annan källa utan att förlora sin position.

## Från v2.0 till v3.0

Funktionerna för v2.1–v2.5 finns på utvecklingsgrenen. [Byta skärm och casta från servern](docs/USER_GUIDE.sv.md#fortsätt-på-en-annan-skärm) · [Mätningar för v2.5](docs/V2_VALIDATION.sv.md#v25-server-och-sändare). Se [guiden för serier och nedladdningar](docs/USER_GUIDE.sv.md#serier-och-nedladdningar-i-utvecklingsversionen).
Automatiska tester täcker seriekort, språkval, simulerad Cast, källsortering, förladdning, omstart och sparad tittarstatus. Flygplanslägestestet i [Android-skriptet](scripts/android-app-test.mjs) återstår att köra i emulatorn.

### v2.1 · Nästa avsnitt med en knapp

Visa nästa osedda avsnitt direkt på seriekortet. Lägg ihop dubbla träffar från biblioteket och Strömmar. Låt användaren ändra tittarstatus per avsnitt eller säsong. Ett nytt avsnitt ska gå att starta med samma ljudspråk, undertext och mottagare som det föregående.

### v2.2 · Säkrare val av källa

Visa varför Kinora föreslår en viss källa. Prioritera rätt avsnitt och språk före upplösning. Låt användaren prioritera snabb start, originalkvalitet eller låg batteriförbrukning. Förbered nästa källa nära avsnittets slut inom användarens gräns för mobildata och stoppa förberedelsen om serien byts.

### v2.3 · Titta utan nät

Erbjud en nedladdningskö för nästa avsnitt med valt ljud och text. Fortsätt en avbruten nedladdning efter omstart. Visa ledigt utrymme och gör automatisk rensning av sedda avsnitt frivillig. Testa i flygplansläge i emulatorn och kontrollera att tittarstatus sparas när uppkopplingen återkommer.

### v2.4 · Fortsätt på en annan enhet

Bygg vidare på [befintliga profiler, parkoppling och synkronisering](docs/USER_GUIDE.sv.md). Skicka positionen när användaren pausar eller väljer att byta skärm. Hantera två enheter som har varit offline samtidigt och låt användaren välja om uppgifterna krockar. Testa att profiler hålls åtskilda och att spärrade enheter förlorar åtkomst.

### v2.5 · Låt hemmaservern ta det tyngsta jobbet

Prova att låta en parkopplad Kinora-server leverera video direkt till tv:n när servern har tillgång till filen. Utvecklingsgrenen stöder även [RD+ och publika torrents](docs/USER_GUIDE.sv.md#rd-och-publika-torrents-via-hemmaservern). Börja med lokala filer och jämför starttid, buffring och bildkvalitet med telefonens omkodning. Testa automatisk växling mellan två kvaliteter med simulerad nätverksbegränsning. Behåll telefonen som uppspelningskälla för den som saknar server.

## v3.0 · Fortsätt på valfri skärm

**Godkännandetestet är ett helt avsnitt.** Starta i en Android-emulator, välj svenskt textspår, byt till en simulerad Cast-mottagare vid 12 minuter och fortsätt på Linux vid 29 minuter. Bryt nätet kort, byt till en ny källa och låt nästa avsnitt börja. Kontrollera samma sekvens med en annan profil. Rätt scen, språk, kö och tittarstatus ska följa användaren genom hela förloppet.

Släpp först en testversion till en liten grupp. Jämför samma mätningar med v2.0 i samma testmiljö. Gör v3.0 stabil när uppgraderingen bevarar biblioteket och testgruppen kan upprepa förloppet utan manuell omstart. Håll personliga källänkar och API-nycklar utanför synkronisering och felrapporter.
