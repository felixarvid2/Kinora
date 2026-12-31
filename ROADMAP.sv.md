# Kinora – färdplan

[English roadmap and implementation history](ROADMAP.md)

## Från v3.0.0 till v4.0.0

I [v3.0.0](docs/releases/v3.0.0.md) går det att fortsätta ett avsnitt på en annan skärm. Målet för v4.0 är att det ska räcka att välja **Spela**. Kinora ska hitta rätt avsnitt, utgåva, ljud, text och sparad scen även om den gamla länken har gått ut.

Versionsstegen är förslag i prioriterad ordning inom varje etapp. Börja med v3.1 och bygg källvalet i v3.2 så att även hemskärmen i v3.3 kan använda det. Behåll öppen källkod, reklamfri uppspelning och lokal användning utan obligatoriskt konto eller hemmaserver. Externa tjänster och synkronisering är frivilliga. Alla etapper ska kunna verifieras med programvara, emulatorer och simulerade mottagare. Fysiska prov är ett komplement.

### v3.1 · Stabilitet och prestanda

[Mätningar och reproducerbara prov för v3.1 och v3.2](docs/V3_1_3_2_VALIDATION.sv.md)

- Mät kallstart, minne och upprepad bläddring i stora bibliotek. Begränsa hur länge och hur mycket omslag och metadata sparas lokalt. Undvik att hämta samma innehåll flera gånger.
- Undersök [fördröjningen vid 42:08](docs/V3_VALIDATION.sv.md#uppföljning-inför-v300) i Cast-provet. Mät video, ljud och undertexter var för sig. Låt tillfälliga avbrott återhämta sig med ett begränsat antal försök och behåll pausläge och position.
- Gör det enkelt att exportera en anonymiserad felsökningsrapport. Följ upp felrapporter från riktiga enheter när de kommer in.

**Kontroll** · Jämför samma arbetslast före och efter. Kör hela timmen med kvalitetsbyten och långa luckor mellan textrader. Redovisa längsta väntan och eventuella spelstopp. Testa också ett permanent fel och kontrollera att rapporten saknar titlar, sökvägar, adresser och hemligheter.

### v3.2 · Spela med ett tryck

- Visa **Spela** eller **Fortsätt** för en film eller det aktuella avsnittet. Behåll manuellt källval och visa varför ett alternativ valdes.
- Låt tittaren prioritera verifierad RD+, upplösning, filstorlek, språk, HDR, Dolby Vision, surround och kompatibilitet med spelaren. Skilj kända egenskaper från gissningar i filnamn. Lär av lyckade starter lokalt.
- Vid fel, prova nästa tillåtna källa för samma avsnitt och klippning. Behåll position och språk. Börja aldrig dela en torrent för att en RD+-länk gick ut. Be om ett val när ingen tillåten träff återstår.

**Kontroll** · Testa ny film och fortsättning vid 29 minuter, långsam leverantör, utgången länk, olika klippningar, fel avsnitt, avbruten start och manuell överstyrning. Kontrollera att två profiler hålls åtskilda och att inget nytt källval sker efter att tittaren lämnat sidan.

### v3.3 · Gemensam hemskärm

[Prov och resultat för v3.3 till v3.9](docs/V3_3_3_9_VALIDATION.sv.md)

Lyft fram en aktuell titel med en stor bild och samma spelknapp som i v3.2. Låt tittaren välja och ordna rader för Fortsätt titta, Nästa avsnitt, nytt från följda serier, populärt, lokala rekommendationer, senast tillagt och Min lista. Samla bibliotek, server och Strömmar utan dubbla kort. Kontrollera att lokala rader går att använda när nätet är nere.

### v3.4 · Serier och bevakningar

Följ en serie, visa kommande avsnitt i en kalender och erbjud aviseringar. Uppdatera säsonger automatiskt, visa antal återstående avsnitt och låt tittaren dölja avslöjande bilder och beskrivningar. Visa nästa avsnitt med bild och avbrytbar nedräkning. Automatisk överhoppning av intro ska vara valfri.

### v3.5 · Undertexter och ljud

Matcha och hämta text från flera valda leverantörer, synkronisera mot ljudet och erbjud frivillig maskinöversättning till svenska. Stöd två samtidiga språk, typsnitt, färg, bakgrund och placering. Kom ihåg språk per serie. Lägg till tydligare dialog och nattläge. Låt servern bränna in bildbaserad text vid Cast.

### v3.6 · Chromecast 2.0

Prova en egen Google Cast Web Receiver med Kinoras bilder vid laddning, spårbyte under uppspelning och knappar för intro och eftertexter där mottagaren tillåter det. Anpassa kvalitet och buffert efter mottagare och nät. Förbered nästa avsnitt och återanslut till samma session. En egen mottagare kräver registrering hos Google och HTTPS-drift. Behåll den nuvarande Cast-vägen som reserv.

### v3.7 · Kinora Server 2.0

Ge administratörer ett webbgränssnitt för behörigheter, aktiva sessioner, processor, minne och bandbredd. Erbjud Docker och Compose, automatiska uppdateringar och schemalagda säkerhetskopior. Visa och kontrollera befintlig hårdvarukodning med Intel QSV, NVIDIA NVENC och AMD via VA-API. Låt servern förnya RD+-länkar och starta nästa avsnitt själv bara med separat, återkallbar behörighet.

### v3.8 · Android TV och Google TV

Förbättra fokus, fjärrkontrollens svarstid och större affischer. Lägg till infällbar sidomeny, röstsökning, Watch Next på systemets startskärm och valfria förhandsvisningar vid fokus. Anpassa bildfrekvens, HDR och surround efter tv:n. Parkoppla mobilen som fjärrkontroll med QR-kod.

### v3.9 · Profiler, personliga förslag och gemensamt tittande

Bygg lokala rekommendationer från historik och liknande titlar. Ge varje profil en egen hemskärm och valfri PIN-kod. Erbjud frivillig koppling till Trakt och AniList. Låt tittare spela från sitt bibliotek i Kinora Servers webbspelare och titta tillsammans med andra inloggade på samma server. Behåll dagens plattformar för apparna.

### v4.0 · Ett helt avsnitt med ett tryck

[Resultat, begränsningar och omprov för 4.0.0](docs/V4_VALIDATION.sv.md)

1. Öppna en profil på tv:n. Ett nytt avsnitt från en följd serie syns på hemskärmen.
2. Tryck på **Spela** en gång. Verifiera utgåva, kvalitet, ljud och text. Hoppa över introt automatiskt om det är aktiverat.
3. Förbered nästa avsnitt inom datagränsen. Stäng av tv:n och fortsätt på mobilen vid samma sekund.
4. Låt länken gå ut. Kontrollera att en tillåten ersättare behåller rätt scen och språk. Upprepa med en annan profil, med och utan server där flödet stöds.

#### Prestandamål för v4.0

| Mätning | Mål |
| --- | ---: |
| Kallstart till användbar hemskärm | < 2 s |
| Cachad sökning till synlig träff | < 0,3 s |
| Onlinesökning till första användbara träff | < 1,5 s |
| Verifierad RD+ till första bild | < 3 s |
| Torrent med god tillgång till fildelare till första bild | < 8 s |
| Fortsätt vid 29 minuter till rätt bild | < 4 s |
| Kompatibel Cast-källa till första avkodade bild på mottagaren | < 4 s |
| Förberett nästa avsnitt till första bild | < 2 s |
| Synkronisering mellan anslutna klienter | < 3 s |
| Återhämtning efter att nätet kommit tillbaka | < 5 s |

Mät från användarens val eller motsvarande händelse. Ange maskin, testfilm, nätvillkor, cacheläge och källa. Redovisa median, 95:e percentil och antal misslyckanden per fall över minst 20 försök. Håll simuleringar och externa tjänster isär. Målen avser kontrollerade prov och påverkas av leverantörer och nät.

## Tidigare plan för v2.0 till v3.0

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

Utgångspunkten för nästa etapp är [v2.5.0](docs/releases/v2.5.0.md). [Byta skärm och casta från servern](docs/USER_GUIDE.sv.md#fortsätt-på-en-annan-skärm) · [Mätningar för v2.5](docs/V2_VALIDATION.sv.md#v25-server-och-sändare). Se [guiden för serier och nedladdningar](docs/USER_GUIDE.sv.md#serier-och-nedladdningar-i-utvecklingsversionen).
Automatiska tester täcker seriekort, språkval, simulerad Cast, källsortering, förladdning, omstart och sparad tittarstatus. [Android-skriptet](scripts/android-app-test.mjs) innehåller även ett test för flygplansläge och återanslutning.

### v2.1 · Nästa avsnitt med en knapp

Visa nästa osedda avsnitt direkt på seriekortet. Lägg ihop dubbla träffar från biblioteket och Strömmar. Låt användaren ändra tittarstatus per avsnitt eller säsong. Ett nytt avsnitt ska gå att starta med samma ljudspråk, undertext och mottagare som det föregående.

### v2.2 · Säkrare val av källa

Visa varför Kinora föreslår en viss källa. Prioritera rätt avsnitt och språk före upplösning. Låt användaren prioritera snabb start, originalkvalitet eller låg batteriförbrukning. Förbered nästa källa nära avsnittets slut inom användarens gräns för mobildata och stoppa förberedelsen om serien byts.

### v2.3 · Titta utan nät

Erbjud en nedladdningskö för nästa avsnitt med valt ljud och text. Fortsätt en avbruten nedladdning efter omstart. Visa ledigt utrymme och gör automatisk rensning av sedda avsnitt frivillig. Testa i flygplansläge i emulatorn och kontrollera att tittarstatus sparas när uppkopplingen återkommer.

### v2.4 · Fortsätt på en annan enhet

Bygg vidare på [befintliga profiler, parkoppling och synkronisering](docs/USER_GUIDE.sv.md). Skicka positionen när användaren pausar eller väljer att byta skärm. Hantera två enheter som har varit offline samtidigt och låt användaren välja om uppgifterna krockar. Testa att profiler hålls åtskilda och att spärrade enheter förlorar åtkomst.

### v2.5 · Låt hemmaservern ta det tyngsta jobbet

I v2.5.0 kan en parkopplad Kinora-server leverera lokala filer, [RD+ och publika torrenter](docs/USER_GUIDE.sv.md#rd-och-publika-torrents-via-hemmaservern) till tv:n. Telefonen är fortfarande standardvalet. Den första jämförelsen av kvalitetsväxling omfattade tio sekunder. Därför börjar nästa etapp med ett helt avsnitt.

## Plan för v2.6 till v3.0

**Målet är att kunna lämna telefonen, återvända till samma scen på en annan skärm och se nästa avsnitt med valda språk.** Börja med stabil uppspelning. Bygg sedan källbyte, självständig serveruppspelning och synkronisering ovanpå den.

Mätvärdena nedan är föreslagna godkännandekrav. Använd samma testfilm och nätprofiler för v2.5.0 och varje ny version. En simulerad Cast-mottagare, lokala testkällor, emulatorer och virtuella maskiner räcker. Redovisa simulerad RD+ separat från eventuella prov med ett aktivt konto.

[Mätningar och testkommandon för v2.6 och v2.7](docs/V2_VALIDATION.sv.md#v26-och-v27-i-utvecklingsgrenen) finns i utvecklingsgrenen.

### v2.6 · Chromecast som håller hela avsnittet

- Kör ett 60 minuter långt avsnitt med rörelse, flera ljudspår och gles svensk text. Jämför telefon och server. Använd sökbar HTTPS, en simulerad RD+-länk och en lokal torrent med en enda fildelare.
- Logga lokalt när första bilden avkodas, hur ofta videon buffrar och var väntan uppstår. Visa en konkret åtgärd i spelaren. Uteslut privata länkar, nycklar och filnamn ur exporterade rapporter.
- Prova både pausad och pågående start vid 0, 12 och 29 minuter. Testa två minuters paus, växling mellan 10 och 2 Mbit/s och ett nätavbrott på fem sekunder. Kontrollera att en avsiktlig paus består.

**Klart när** första bilden ligger inom en sekund från rätt scen i varje försök. Minst 19 av 20 starter per testfall ska ge bild inom fem sekunder för kompatibel H.264 och tio sekunder för omkodning till 720p. Vid tillgänglig källa ska avsnittet gå klart utan manuell omstart. Efter ett avbrott ska bild och rätt text återkomma inom tio sekunder från att nätet är tillbaka, om uppspelningen var igång.

### v2.7 · Snabbare RD+ och torrenter med säkert källbyte

- Visa de första användbara träffarna medan övriga tillägg söker. Skilj rapporterad RD+ från en länk som just har kontrollerats. Avbryt gamla sökningar när användaren byter titel.
- Förnya en utgången medielänk och kontrollera avsnitt, fil och språk. Vid en annan klippning får användaren bekräfta positionen. Starta aldrig BitTorrent automatiskt efter ett RD+-fel.
- Prioritera filhuvud, index och den sparade scenen vid torrentsökning. Förbered nästa avsnitt bara när den pågående uppspelningen har tillräcklig buffert och användarens datagräns tillåter det.

**Klart när** en långsam leverantör inte fördröjer första användbara träffen med mer än 0,5 sekunder jämfört med enbart den snabba leverantören i samma test. Vid utebliven torrentdata ska en annan källa gå att välja inom fem sekunder. Prova utgången RD+-länk och saknade torrentdelar vid 29 minuter. Rätt avsnitt, position och språk ska bevaras vid byte till samma klippning.

### v2.8 · Låt tv:n fortsätta när telefonen stängs

- Ge hemmaservern ansvar för den aktiva uppspelningen, kön och tittarpositionen när användaren uttryckligen valt servern. Låt en parkopplad enhet återansluta som fjärrkontroll utan att ladda om videon.
- Stöd externa textfiler och ljudfördröjning via servern. Visa före start om ett valt spår kräver telefonen. Behåll valet att casta direkt från telefonen.
- Begränsa varje tillstånd till vald profil, fil och mottagare. Förnya kortlivade länkar medan sessionen är giltig. Kräv skyddad överföring av känsliga länkar. Om en ny RD+-länk kräver telefonen ska positionen sparas och appen tala om hur man fortsätter.

**Klart när** telefonappen kan avslutas i 15 minuter utan att tv:n stannar för en källa som servern har fortsatt åtkomst till. Öppna appen igen och styr samma session inom fem sekunder. Testa extern svensk text med 500 ms förskjutning och att återkallad åtkomst stoppar nya segment. Ingen API-nyckel får lämna klienten vid överlämningen.

### v2.9 · En gemensam kö per profil

- Samla lokala, nedladdade och streamade versioner av samma avsnitt på ett kort. Behåll separata klippningar och låt användaren välja version. Visa nästa osedda avsnitt på alla synkroniserade enheter.
- Utöka den frivilliga synkroniseringen till kö, språk och textvariant. Behåll källadresser, lokala sökvägar och leverantörsnycklar på respektive enhet.
- Hantera enheter som varit offline samtidigt. Visa båda positionerna vid konflikt. Låt ett uttryckligt val av sett eller osett överleva gamla uppdateringar.

**Klart när** två enheter kan ändra samma avsnitt i flygplansläge, lösa konflikten en gång och sedan visa samma kö, tittarstatus och nästa avsnitt efter omstart. En andra profil ska förbli opåverkad. Kontrollera även att uppgradering från v2.5.0 och återställning av säkerhetskopia fungerar.

## v3.0 · Fortsätt på valfri skärm

**Godkännandetestet är ett helt avsnitt.** Se [testresultat och provsteg för v3.0.0-rc.1](docs/V3_VALIDATION.sv.md).

1. Starta i en Android-emulator med engelskt ljud och svensk text.
2. Byt till en simulerad Cast-mottagare vid 12 minuter. Avsluta telefonappen under serveruppspelningen.
3. Bryt nätet kort. Låt källan gå ut och byt till samma avsnitt från en annan källa.
4. Fortsätt på Linux vid 29 minuter. Låt nästa avsnitt börja med samma språk och kontrollera att det föregående markeras som sett exakt en gång.
5. Upprepa med en annan profil. Kör även ett separat flöde utan hemmaserver där telefonen är kvar som sändare.

**Släpp först en testversion.** Kör hela förloppet tre gånger i följd per profil utan manuell omstart. Jämför starttid och buffring med v2.5.0 och behåll gränserna från v2.6. Verifiera uppgradering och återställning för Android, Windows, Linuxpaketet och Flatpak under Wayland. Publicera stabil v3.0 när testen går igenom och testgruppen kan upprepa flödet utan att förlora bibliotek, kö eller tittarposition.
