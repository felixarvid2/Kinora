# Användarguide för Kinora

*[This guide in English](USER_GUIDE.md)*

Den här guiden är för dig som använder Kinora. Hur du bygger programmet från
källkoden står i [README](../README.md), och hur du skriver tillägg står i
[PLUGINS.md](PLUGINS.md) (båda på engelska).

Kinora är i ett tidigt skede. Allt som beskrivs här finns och är testat. När
något bara har provats i liten skala säger guiden det.

![Kinoras startsida: fortsätt titta, näst på tur och nyligen tillagda filmer](images/home.webp)

*Skärmbilderna i guiden visar exempelbiblioteket i webbläsarens
förhandsvisning (påhittade titlar, genererade titelkort) med engelskt
gränssnitt. Programmet ser likadant ut med dina egna filer.*

## Installera

**Windows (64-bitars):** ett installationsprogram med allt Kinora behöver,
även libmpv och ffmpeg. Ladda ner filen som slutar på `x64-setup.exe` från
[utgåvorna](https://github.com/felixarvid2/Kinora/releases) och kör den. Den
installerar Kinora för ditt eget konto, utan
administratörsrättigheter. Windows varnar för att utgivaren är okänd, eftersom
programmet inte är signerat: välj **Mer information → Kör ändå**. Du tar bort
Kinora som andra program, under Inställningar → Appar i Windows. Det finns
ingen automatisk uppdatering än.

**Android 8 eller senare (telefoner, surfplattor och tv):** en app som en
`.apk`-fil, med libmpv och ffmpeg inuti. Öppna
[utgåvorna](https://github.com/felixarvid2/Kinora/releases) på telefonen och
ladda ner filen som slutar på `arm64.apk` (`x86_64.apk` är för Chromebook och
emulatorer med Intel- eller AMD-processor). Android frågar om webbläsaren får
installera appar, eftersom den här inte kommer från en butik. Installera en ny
version ovanpå den gamla så finns biblioteket kvar. Officiella Androidversioner av
Kinora söker efter uppdateringar på GitHub vid start och var sjätte timme
när appen är öppen. Kinora hämtar rätt APK för enheten, även via mobildata,
och kontrollerar filens kontrollsumma och Kinoras signatur. Tryck på
**Installera** för att öppna Androids installationsprogram. Om Android ber
om tillstånd, tillåt Kinora att installera appar, gå tillbaka och tryck på
**Installera** igen. Du kan skjuta upp installationen, söka manuellt eller
stänga av automatisk hämtning under **Inställningar → Om**. Läs mer under
[Kinora på Android](#kinora-på-android), och hur du installerar den på en tv
under [På en tv](#på-en-tv).

**Ubuntu 24.04 och andra Debianbaserade system (amd64)** använder ett
`.deb`-paket. Hämta filen som slutar på `_amd64.deb` från
[utgåvorna](https://github.com/felixarvid2/Kinora/releases) och öppna den i
pakethanteraren. Om du vill bygga och installera från källkod kan du köra
följande kommandon i projektmappen.

```bash
npm install
npx tauri build --bundles deb
sudo apt install ./target/release/bundle/deb/Kinora_*_amd64.deb
```

Kinora söker på GitHub vid start och var sjätte timme medan appen är öppen.
Nyligen hämtade resultat återanvänds. Appen hämtar det nya paketet och
kontrollerar GitHubs SHA-256-kontrollsumma, paketnamn, processorarkitektur
och version. Paketet är osignerat. Klicka på **Installera**, bekräfta i
pakethanteraren och starta om Kinora. Under **Inställningar → Om** kan du
söka manuellt, stänga av automatisk hämtning och se var filen ligger. Om en
arkivhanterare öppnas kan du öppna filen med en pakethanterare eller köra
`sudo apt install ./Kinora_amd64.deb` i den angivna mappen.

**Linux med Flatpak (x86-64)** stöder Wayland och X11 från och med byggen efter v1.0.0. Paketet för v1.0.0 kräver X11 eller XWayland. Kör följande i mappen med den nedladdade filen.

```bash
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user --bundle ./Kinora_*_x86_64.flatpak
flatpak run io.github.felixarvid2.Kinora
```

Flatpak hämtar GNOME:s körtid från Flathub. Kinora har ett separat bibliotek
och kan läsa mapparna Videor och Musik samt skriva i Hämtningar. Ge åtkomst
till andra mappar med [Flatseal eller ett kommando](../packaging/flatpak/README.md#permissions).
För att uppdatera Kinora stänger du appen, hämtar nästa `.flatpak` och kör
installationskommandot igen. Appens automatiska Debian-uppdatering är avstängd
i Flatpak.

På andra system bygger du Kinora från källkoden.
[README](../README.md#1-install-the-dependencies) listar vad varje system
behöver (libmpv och ffmpeg samt de vanliga byggverktygen) och kommandona för
att bygga och starta programmet.

- **Linux** är där hela programmet byggs och testas, även som installerat
  `.deb`-paket (Ubuntu 24.04).
- **Windows:** ett automatiskt test installerar och använder programmet. Det
  läser in en mapp och spelar en film. Den datorn har varken ljud eller
  grafikkort, och Kinora har inte provats på vanliga datorer än.
- **macOS:** allt utom uppspelningen (som behöver libmpv) kompileras och
  testas där automatiskt. Själva programmet har inte körts där än.

## Spela upp något direkt

- **En fil:** tryck på **Ctrl+O**, eller starta Kinora med en fil
  (`kinora /sökväg/till/film.mkv`).
- **En ström:** klistra in en `http(s)://`- eller HLS-adress under
  **Strömadress** på sidan **Nätverk**.

Videon visas i ett eget spelarfönster (mpv). På Linux med Wayland eller X11 kan du i stället
visa den inne i Kinora, på sidan **Spelas nu** (Inställningar → Uppspelning →
Videovisning → Inbäddad, experimentell). På Wayland ritas den inbäddade
bilden med processorn i högst 1920 × 1080 pixlar. Välj separat fönster för
högre upplösning eller om uppspelningen hackar. Sidan **Spelas nu** och raden längst
ner i huvudfönstret styr uppspelningen. Där finns:

- **Grunder:** paus, spolning, stegning bild för bild, hastighet (0,1–8×) och
  volym (upp till 150 %).
- **Spår:** ljud- och undertextspår, undertextfiler bredvid videon (upp till
  32, efter namn och språk) och fördröjning av undertexter och ljud.
- **Navigering:** kapitel, A–B-slinga, skärmbilder (sparas i mappen
  `screenshots`), bildformat, helskärm och alltid överst.
- **Bild:** ljusstyrka, kontrast, mättnad, gamma och nyans.

Kinora minns var du slutade, med de spår och fördröjningar du valde, och
fortsätter därifrån nästa gång. Det du inte har sett klart finns under
*Fortsätt titta* på startsidan. När du har passerat gränsen för *sedd* (90 %
om du inte ändrar den, Inställningar → Uppspelning) räknas objektet som sett.

Öppna en titel i **Strömmar** och välj **Spara serien i TV-serier** eller
**Spara i Filmer**. Tryck på affischen under **Från Strömmar** i biblioteket
för att öppna beskrivningen, avsnitten och källorna. En grön bock visar
sedda avsnitt. För påbörjade avsnitt ser du tittad tid och en förloppsindikator.
Du kan byta källa för samma avsnitt och fortsätta där du slutade.
Tar du bort länken behåller du historiken och eventuella nedladdningar.

Tryck på ett kort under **Fortsätt titta** för att återuppta uppspelningen.
Kinora använder en nedladdad kopia om den finns. Annars försöker appen öppna
samma fil i en offentlig torrent, förnya länken till samma Real-Debrid-fil
eller öppna en sparad HTTPS-adress. När en torrent öppnas kan andra
fildelare se din IP-adress. Listknappen på kortet låter dig byta källa direkt.
För äldre poster kan du behöva välja källa en gång till. Tiden följer med.

Om Kinora känner till båda speltiderna och de skiljer sig med minst
30 sekunder får du välja var du vill fortsätta. Det gäller också om din
sparade tid ligger vid eller efter slutet på den nya videon. Förslaget
utgår från hur stor del du sett. Om du sett 29 minuter av en timme blir
förslaget 24:10 i en 50 minuter lång version. Scenerna kan ha flyttats.
Kinora frågar också om filnamnet tyder på en annan utgåva, till exempel
*Extended*, eller om filerna har olika antal kapitel eller kapitelstarter
som skiljer mer än fem sekunder. Kapitel går att jämföra när båda filerna
har dem och den tidigare positionen sparades med kapiteltider.

Tryck på **Förhandsvisa scen** för att se en bild vid den föreslagna
tiden. Justera med reglaget eller knapparna för tio sekunder. Bilden
uppdateras när du släpper reglaget. Du kan välja den sparade tiden om den
ryms i filmen. Bekräfta först när du hittat rätt scen. **Avbryt** behåller
din tidigare position. Bilden kräver att miniatyrbilder är aktiverade och
att källan tillåter en separat läsning.

### Välj spår för serien eller bara ett avsnitt

I spelarens ljud- eller textmeny ser du språket och typen av spår, till
exempel **Svenska · Dubbning** eller **Engelska · Hörselskadade**.
Kinora matchar språk och typ när spårnumren ändras. Om flera inbäddade
spår saknar språk kan du jämföra textprov eller pausa och lyssna på sex
sekunder av ett ljudspår. Du väljer sedan spåret separat. Förhandsvisning
gäller uppspelning i appen och kräver en källa som går att söka i.
Bildbaserade undertexter kan sakna textprov.

Ändringar gäller normalt serien. Slå på **Spara ändringar bara för det
här avsnittet** innan du ändrar ljud, första eller andra textspår eller
fördröjning. Det går också att välja **Av**. Undantagen sparas i profilen
på enheten och gäller även om du öppnar avsnittet igen. Stäng av reglaget
för att rensa dem. Om en ny källa saknar den önskade textvarianten kan
du välja ett annat spår för uppspelningen utan att ändra seriens val.

Om en RD+-källa i Strömmar har gått ut hämtar Kinora nya träffar för
samma film eller avsnitt. Vid automatiskt källval kan Kinora också byta
källa under pågående lokal uppspelning. Appen sparar först din position och
kontrollerar kända ljud- och textspråk innan den fortsätter. Vid manuellt
källval eller om ingen källa passar, tryck på **Välj en annan källa**.
RD+ visar vad leverantören rapporterar som
cachat. Kinora kontrollerar videon när du väljer den. Med **Uppdatera RD+**
gör du en ny sökning. **Visa alla källor** visar även andra alternativ.
Kinora startar ingen lokal torrent när en RD+-länk slutar fungera.

**Hoppa över intro** och **Hoppa över eftertexter** finns i spelaren och
i mobilens Cast-vy. Kinora använder namngivna kapitel i filen. Om uppslag
på nätet är aktiverade kan Kinora också fråga IntroDB efter tider med
titelns IMDb-id och eventuella säsongs- och avsnittsnummer. Tiderna kan
skilja sig mellan utgåvor. Utan markeringar kan du visa kontrollerna och
hoppa 90 sekunder framåt i början av ett avsnitt eller till den angivna
tiden nära slutet. Hoppen sker bara när du trycker på knappen.

Kort för strömmar kan visa en avsnittsbild, bakgrund eller affisch från
katalogen. Om bilden saknas eller du har stängt av metadatauppslag på nätet
kan Kinora ta en bildruta ur en lokal video eller en cachad torrentfil.
Du styr det med **Skapa miniatyrbilder** under **Inställningar → Bibliotek**.

### Spela med ett tryck i Strömmar

Öppna en titel och tryck på **Spela** eller **Fortsätt**. För en serie
föreslår Kinora det senast påbörjade avsnittet, annars det första osedda.
Välj ett annat avsnitt i listan om du vill. Tiden på knappen visar var
du slutade. Om videon redan är öppen fortsätter samma spelare med dina
valda spår. Du kan också starta från ett sparat titelkort i biblioteket.
Där kontrolleras först om du har en nedladdad kopia.

Under knappen ser du varför Kinora föreslår källan. En fil kan exempelvis
vara den du använde sist, ha svenska som angivet ljudspråk eller ha ett
filnamn som tyder på 1080p. Uppgifter från filnamn är uppskattningar.
**Välj källa** öppnar listan för manuellt val.

I källistan kan du se vem som rapporterat en RD+-träff. **Uppspelning
bekräftad nu** gäller den aktiva videon. Ett kontrollerat filnamn betyder
att Kinora har läst torrentens fillista. Upplösning och filtyp som härletts
ur namnet visas som uppskattningar. Du kan välja en användbar träff även
om ett annat tillägg fortfarande söker.

När en manuellt vald torrent buffrar ser du hur många delar vid scenen
som är verifierade. Kinora utgår från din sparade position tills spelaren
begär rätt del av filen. Väntetiden uppskattas från saknade delar och
aktuell hastighet. Utan mätbar hastighet visas **Väntar på data**.
Tryck på **Välj en annan källa** om delarna uteblir. Kinora startar ingen
fildelning för att sortera träffar.

På Android TV får spelknappen fokus när ett förslag är klart. Tryck
**OK** för att spela eller gå åt höger och tryck **OK** för att välja
källa. Har du redan flyttat fokus låter Kinora det ligga kvar.

Under **Inställningar → Uppspelning → Spela med ett tryck i Strömmar**
kan du prioritera RD+ eller HTTPS, upplösning, SDR, HDR, Dolby Vision,
ljud, språk och kompatibilitet. **Endast RD+** utesluter vanliga
direktlänkar. En storleksgräns utesluter även filer som saknar uppgift om
storlek. Inställningarna gäller din profil på den här enheten. Vid lika
alternativ kan de senaste 16 uppspelningsformaten avgöra. Stäng av
**Lär av lyckade starter** för att radera dessa uppgifter.

Om länken går ut kan Kinora prova högst två andra källor
för samma film eller avsnitt. Tydligt avvikande klippningar väljs bort.
Om källorna saknar märkning kan Kinora inte säkert avgöra klippningen.
Kontrollera då speltiden. Inloggningsfel, begränsningar från tjänsten och
nätfel avbryter källbytet. Du kan stänga av **Prova en annan passande källa**.

Automatiskt källval startar ingen lokal fildelning och lägger inte till
nya överföringar i ditt RD-konto. För en magnetlänk med RD+-träff söker
Kinora först bland de 50 senaste överföringarna. Vid behov kontrolleras
ytterligare två sidor med 50 överföringar per sida. Ett
Stremio-tillägg kan i stället ge en direkt spelbar RD+-länk. Om ingen
källa passar kan du välja själv. Vill du starta en torrent väljer du den
manuellt. En redan sparad torrent kan fortfarande öppnas direkt via
**Fortsätt titta**.

Se även [prov och mätningar för v3.1 och v3.2](V3_1_3_2_VALIDATION.sv.md)
och [kontroller av källval i v4.1.2](V4_1_2_VALIDATION.sv.md).

### Casta till Chromecast (experimentellt)

I **Strömmar** väljer du **Källor → Kvalitet → Chromecast** för att visa
filer som troligen fungerar. Filtret använder filtyp och uppgifter om video
och ljud. För att passa äldre modeller döljer det bland annat 4K och HEVC.
Välj **Alla** för att se hela listan.

Om filtypen är okänd kan du välja **Kontrollera torrentformat**. Kinora
hämtar då fillistor för att hitta rätt fil. Andra fildelare kan se din
IP-adress under kontrollen. Videon hämtas först när du väljer att spela den.

1. Anslut telefonen eller datorn och Chromecast till samma lokala nätverk.
2. Starta videon i Kinora. För en film från Internet Archive kan du välja
   **BitTorrent** eller **HTTPS** i **Strömmar**. Välj helst MP4 med H.264 och AAC.
3. Välj undertext under **Undertexter** och kontrollera att texten ligger rätt.
   Du kan använda **Hitta undertexter…** eller öppna en SRT-fil.
4. Välj **Casta till Chromecast** på **Spelas nu**, kontrollera vilket
   undertextspår som visas och välj din tv. Om listan är tom kan du skriva
   in Chromecastens lokala IPv4-adress.

Kinora skickar videon och det valda textspåret (WebVTT) till tv:n via
lokalnätet. Låt appen vara igång och tillåt inkommande trafik från tv:n
i brandväggen. Använd ett nätverk du litar på. Videon och texten går över
HTTP. Gästnät som isolerar enheter fungerar inte.

Pausa, spola och ändra volymen i Kinora. **Sluta casta** lämnar filmen pausad
vid tv:ns position. Välj **Undertexter** för att byta spår eller stänga
av texten. Kinora laddar om filmen på tv:n vid samma position. För inbäddade
bildbaserade spår som PGS väljer du **Automatisk** med Kinora Server 3.5
eller senare. Servern bränner in texten i videon. Håll fördröjningen inom
tio sekunder. På tv:n visas bara den första undertexten. Med **Ljudspår**
kan du byta ljudspråk under uppspelningen. Kinora behåller positionen
och låter en pausad film vara pausad under bytet.

Googles standardmottagare fungerar utan extra inställningar. Under
**Inställningar → Uppspelning → Chromecast** kan du ange **App-id för Kinora Web Receiver**
för en [registrerad mottagare](CAST.md#kinora-web-receiver) som du litar på.
Den får titeln, en tillfällig videolänk och, när uppslag är på, en offentlig
omslagsbild om en sådan finns. På en tv som förmedlar knapptryckningar kan
du öppna spårmenyn med piltangenterna. Tryck OK när knappen för intro eller
eftertexter visas för att hoppa. Om mottagaren saknas eller avvisar
formatet försöker Kinora med standardmottagaren. Rensa fältet för att
alltid använda den.

Med automatisk uppspelning kan nästa strömmade avsnitt starta på samma tv.
Du kan avbryta under de sista tio sekunderna. Nästa avsnitt ärver språk
och tidsförskjutning för ljud och text. Ett påbörjat avsnitt har förtur
för sina egna sparade val. Kinora minns även ljudspåret för en film
från Strömmar när du byter källa eller öppnar en nedladdad kopia.

Kinora använder spårens språk och namn för att skilja vanligt ljud från
syntolkning och kommentarspår. Om rätt ljud saknas eller språket är
okänt stannar videon i pausläge. Välj ett av de tillgängliga spåren för
att fortsätta eller välj en annan källa. På Android lämnar bakåtknappen
videon pausad. Du kan också stänga av undertexterna. SDH och CC beskriver
även ljud och vem som talar. **Bara vissa repliker** visas på spår som
bara översätter delar av dialogen eller text i bilden.

Välj **Automatisk** för att behålla ett alternativt ljudspår eller en
ljudförskjutning när du castar. Vid behov bearbetar Kinora ljudet före
överföringen. En kompatibel H.264-videoström kan då kopieras direkt.

Välj **Automatisk** när du strömmar en video med inbyggda undertexter.
Kinora skickar då videon och det valda textspåret i korta delar från
uppspelningspositionen. Du ser vilket steg som pågår i anslutningsrutan
och kan avbryta. Kontrollera att en eventuell VPN tillåter lokal trafik
om tv:n inte kan hämta videon.

Kinora väntar på att tv:n ska börja spela. Om mottagaren avvisar
formatet i läget **Automatisk** försöker Kinora igen med ett annat
format i högst 720p. Om starten misslyckas förblir telefonen pausad.
Om tv:n inte hämtar undertexten visas en varning och filmen fortsätter.

Om filmen har en känd längd och går att spola i kan **Automatisk** börja
vid den sparade scenen. Korta hopp i den del som redan är klar kan göras
direkt på tv:n. Använd tidslinjen i Kinora om du vill gå tillbaka till en
scen före den där du började casta.

Om bilden står still i ungefär åtta sekunder försöker Kinora fortsätta
från den senaste bekräftade positionen. Om bara styrningen tappade
kontakten kan Kinora återansluta till det som redan spelas på tv:n.
När du själv pausar är kontrollen avstängd. Om försöket misslyckas ligger
felmeddelandet kvar tills du stänger det. **Förbereder mer video…** betyder
att telefonen behöver mer spelbar video. Vid **Väntar på tv:n** ser du hur
många sekunder som är klara att spela.

När du öppnar Cast kontrollerar Kinora videon, ljudspåret och undertexten.
Om enheten behöver koda om bilden kontrollerar Kinora också att FFmpeg
har en H.264-kodare. Du ser hur uppspelningen är tänkt att fungera och
om din enhet eller Kinora Server ska göra jobbet. Under uppspelningen ser
du vilken metod som används, även om Kinora behövde byta vid starten.

**Cast-kvalitet** kan ändras även under uppspelning från den här enheten.
Tv:n kan behöva ladda om vid samma scen. En pausad film förblir pausad.
Kinora Server anpassar kvaliteten automatiskt. Om Kinora tappar kontakten
med tv:n försöker den först återansluta till den pågående filmen. Om
försöken tar slut kan du bekräfta att tv:n har stannat och välja **Fortsätt
på den här enheten**. För en ström som behöver en ny länk väljer du en
annan källa vid den sparade positionen.

Kinora kommer ihåg fungerande kvalitet per tv i den lokala profilen.
Tv-apparater som upptäcks i nätverket känns igen via sitt Cast-id när det
finns. Vid manuell anslutning används IP-adressen. Ett eget kvalitetsval
går före det sparade. Med **Använd sparade tv-val** väljer Kinora den
sparade kvaliteten när den passar filmen. Välj **Återställ sparade tv-val** för att rensa
profilens val. Behörigheter för serveruppspelning sparas aldrig här.

**Automatisk** kan skicka
kompatibla MP4- och WebM-filer direkt utan inbyggda undertexter. När du
återupptar en MP4-fil med H.264 kan Kinora packa om videon från den sparade
scenen. Vid behov kan Kinora koda om ljudet till AAC i stereo eller videon
till H.264. Välj
**Originalkvalitet** för att skicka filen oförändrad. Valen **Konvertera till 1080p** och
**Konvertera till 720p** kodar alltid om videon upp till vald upplösning. Välj **Alla**
under Källor om du vill prova exempelvis HEVC.

Kinora använder FFmpeg på telefonen eller datorn. För att koda om video
behöver Android en fungerande H.264-kodare i MediaCodec. På dator behövs
libx264. På Android kan du släcka skärmen medan du castar. Låt appen vara
igång och anslut gärna laddaren om du ska titta länge. Om du spolar utanför
den del som är klar kan det ta några sekunder för tv:n att ladda om.

### Kortkommandon

| Tangent | Vad den gör |
| --- | --- |
| Mellanslag eller K | Spela upp/pausa |
| ← / → | Hoppa bakåt/framåt ett hoppsteg (normalt 10 s) |
| J / L | Hoppa bakåt/framåt 60 sekunder |
| ↑ / ↓ | Höj/sänk volymen |
| M | Ljud av |
| [ / ] | Långsammare/snabbare; Backsteg för normal hastighet |
| , / . | Föregående/nästa bildruta |
| Page Up / Page Down | Föregående/nästa kapitel |
| P / N | Föregående (eller börja om)/nästa i kön |
| B | A–B-slinga: ange A, ange B, ta bort |
| S | Skärmbild |
| F | Helskärm |
| Ctrl+O | Öppna en fil |
| / eller Ctrl+K | Sök i alla bibliotek |

Hela listan finns under **Inställningar → Kortkommandon**.

## Kinora på Android

Appen är hela Kinora och ingen fjärrkontroll: den spelar filer på telefonen,
bygger bibliotek av dem och når nätverksresurser och Kinoraservrar. Sidorna är
desamma som på datorn. Du hittar **Strömmar** i raden längst ner och
**Musik** under **Mer**.

- **Dina filer:** första gången du väljer en fil eller mapp ber Kinora om
  åtkomst till alla filer. Ett bibliotek behöver det för att hitta undertexter
  och bilder bredvid en film. Nätverksresurser, servrar och filer som öppnas
  från andra appar fungerar utan.
- **Titta:** en film fyller skärmen och vänder den på sidan. Tryck på filmen för
  att visa reglagen, och tryck två gånger till vänster eller höger för att hoppa
  10 sekunder.
- **Minispelaren** visas när du går tillbaka från en film på telefonen eller
  surfplattan. Dra rutan dit du vill, tryck på den för helskärm eller tryck
  på krysset för att stoppa filmen. Pausa och fortsätt med knappen under rutan.
- **Bild-i-bild** startar automatiskt när du går till hemskärmen eller byter
  app medan en video spelas på enheten. Det fungerar även från minispelaren.
  Om enheten saknar stöd eller om bild-i-bild är avstängt för Kinora i
  Androids inställningar pausas videon när appen lämnar skärmen. Musik,
  pausade filmer och uppspelning via Chromecast öppnar ingen ruta.
- **Musik** fortsätter när du lämnar appen och med släckt skärm. Du styr den från
  aviseringen, låsskärmen och knapparna på ett headset. Den ger plats åt samtal.
- **Från andra appar:** välj Kinora under *Öppna med* för en film eller låt i en
  filhanterare.
- **Skärmbilder** sparas bland telefonens bilder, i `Pictures/Kinora`.
- **"Kinora behöver en nyare version av Android System WebView":** den del av
  Android som visar sidorna är för gammal. Uppdatera *Android System WebView*
  och *Chrome* i Play Butik och öppna sedan Kinora igen.

Kortkommandon, valet av videofönster och *alltid överst* finns bara på datorer,
och bild-i-bild saknas. ffmpeg på telefonen kan inte läsa AV1, så sådana filmer
spelas upp men får ingen miniatyrbild.

### På en tv

På Android TV och Google TV använder du samma app med fjärrkontrollen.

- **Installera:** lägg filen som slutar på `arm64.apk` på tv:n, till exempel med
  ett usb-minne, och öppna den med en filhanterare där. Säger Android att appen
  inte fungerar på tv:n tar du den som slutar på `arm32.apk`: många tv-apparater
  och tv-boxar kör en 32-bitars Android.
- **Ta dig fram:** pilarna flyttar den orange ramen, OK väljer och Tillbaka går
  tillbaka. Vänster från sidan leder till menyn.
- **Sök i Strömmar** med sökrutan ovanför flikarna eller den i en flik.
  Pilarna låter dig passera sökrutan. Tryck **OK** för att skriva och
  **Tillbaka** för att stänga tangentbordet och behålla sökningen.
- **Titta:** vänster och höger hoppar 10 sekunder, OK pausar, och upp eller ner
  leder till knapparna, till exempel undertexter. Fjärrkontrollens egna knappar
  för uppspelning, paus och spolning fungerar också.
- **Dina filer:** när Kinora ber om åtkomst till alla filer kan Android visa en
  lista med appar: slå på reglaget för Kinora och tryck sedan Tillbaka.

#### Fjärrkontroll och startskärm i utvecklingsversionen

Från en affisch går du åt vänster till sidomenyn. Höger eller Tillbaka
stänger menyn och återgår till ditt senaste val. Välj **Röstsökning** i
menyn eller använd sökknappen på fjärrkontrollen om Android skickar den
till Kinora. Tv:ns rösttjänst hanterar mikrofonen och kan använda nätet.
Kinora får söktexten. Det går också att passera sökfälten med pilarna
och trycka OK när du vill skriva.

Under **Inställningar → Gränssnitt** kan du välja affischstorlek och
slå på två funktioner som är avstängda från början.

- **Förhandsvisa vid fokus** visar information när du stannar på en
  affisch. Lokala filmer och avsnitt kan visa tre sekunders ljudlös
  förhandsvisning när miniatyrbilder är aktiverade. Strömmar kan visa
  omslag utan att starta en videoström.
- **Fortsätt titta på tv:ns startskärm** låter Android visa titlar och
  tittpositioner från den aktiva profilen för alla som använder tv:n.
  Kinora skickar upp till tolv påbörjade filmer och avsnitt eller nästa
  avsnitt i en serie. Öppna ett kort för att fortsätta i rätt profil.
  När du stänger av funktionen tar Kinora bort sina kort. Tv:ns startapp
  avgör vilka kort som syns. Google TV kan kräva godkännande av Google.

#### Använd mobilen som fjärrkontroll

1. Anslut tv:n och mobilen till samma betrodda hemnät. Tv:n kan ha
   nätverkskabel. Gästnät som isolerar enheterna fungerar inte.
2. Välj **Inställningar → Gränssnitt → Parkoppla mobil** på tv:n.
   Skanna QR-koden med mobilkameran inom två minuter. Öppna sidan i
   webbläsaren och behåll fliken öppen. Du behöver inget serverkonto.
3. Jämför de sex siffrorna i mobilen och på tv:n. Välj **Koderna stämmer**
   med tv:ns fjärrkontroll inom en minut om de är lika. Välj annars Avbryt.
4. Använd pilarna, OK och Tillbaka på mobilen. Knapparna för uppspelning,
   paus, stopp och spolning styr Kinora. Tryck **Koppla från** på mobilen
   eller **Koppla från mobilen** i tv:ns sidomeny eller inställningar.

QR-koden gäller en gång för en mobil. Styrningen går via lokal HTTP utan
kryptering. Använd den bara på nät där du litar på övriga deltagare. Den
som styr mobilen kan navigera i Kinora på tv:n. Parkopplingen upphör vid
nätverksbyte, profilbyte, när tv-appen går i bakgrunden, efter 20 minuter
utan knapptryckningar eller senast efter fyra timmar. Skanna en ny kod
om du läser om webbsidan.

#### Anpassa bild och ljud

Under **Inställningar → Uppspelning → Bild och ljud på tv** kan du stänga
av automatiken separat. Inställningarna gäller uppspelning på tv:n i
Kinora. En Cast-mottagare styr sin egen bild och sitt eget ljud.

- Från Android 11 kan Kinora be om filmens bildfrekvens utan avbrott.
  Android väljer om tv:n ska växla. Vid paus släpps önskemålet.
- HDR10 och HLG används när filmen, skärmen och videoytan stöder samma
  HDR-läge med tio bitar. Annars anpassar spelaren färgerna till SDR.
  Starta om Kinora om du slår på HDR under pågående uppspelning.
- Surroundljud skickas som avkodat PCM, upp till 7.1, när ljudutgången
  anger stöd. Vid osäkerhet används stereo. Stäng av surround om ljudet
  är fel med en viss tv eller förstärkare.

## Bygg ett bibliotek

1. **Inställningar → Bibliotek → Lägg till ett bibliotek.** Välj en typ:
   filmer, tv-serier, anime, musik, hemvideor eller övriga videor. Lägg sedan
   till en eller flera mappar.
2. Kinora skannar mapparna. Programmet läser varje fils uppgifter med ffprobe,
   räknar ut titlar, år, säsonger och avsnitt (eller artister, album och låtar)
   och gör miniatyrbilder. Dina filer ändras aldrig.
3. Nya och ändrade filer kommer med automatiskt medan Kinora är igång. Det är
   inställningen *Bevaka mappar* under Inställningar → Bibliotek. Du kan också
   trycka på **Skanna** på en bibliotekssida, eller slå på en skanning vid
   varje start.

Namnge filerna som vanligt: `Filmtitel (2019).mkv`, `Serie/Season 01/Serie
S01E02.mkv`, `Artist/Album/01 Låt.flac`. Bilder bredvid filerna används före
allt som laddas ner, till exempel `poster.jpg`, `folder.jpg`, `cover.jpg`,
`fanart.jpg`, `<fil>-poster.jpg` eller `season01-poster.jpg`. Det gäller också
Kodis `.nfo`-filer (`movie.nfo`, `tvshow.nfo`, `album.nfo` och liknande). En
bild måste vara en riktig JPEG-, PNG- eller WebP-fil på högst 32 MiB. En tom
fil, en textfil eller en mapp med en bilds namn hoppas över, och det gör också
filerna efter de första 5 000 i en mapp. Ett årtal i en titel hör till titeln:
`2001 A Space Odyssey (1968)` är filmen från 1968, och `1917` och `2012` är
titlar, inte årtal. En del före årtalet hör också till titeln:
`Dune Part Two (2024)` är en egen film, medan `Film (2000) part1` och `part2`
är en film i två filer.

Länkar i en biblioteksmapp följs bara när de pekar inom samma mapp, och varje
fil eller mapp används en gång. En länk som pekar utanför mappen, går runt i en
cirkel, är trasig eller leder mer än 64 mappar djupt hoppas över. Skanningen
läser den inte, och **detaljer** för den senaste skanningen visar sökvägen och
varför. En länk till en fil i mappen är samma objekt som filen själv, inte en
andra kopia.

### Metadata och bilder

Efter varje skanning slår Kinora upp objekten på nätet. Bara säkra träffar
används.

- **Tv-serier** hämtas från TVmaze och **musik** från MusicBrainz. Ingen av dem
  kräver konto.
- **Filmer** kräver en gratis API-nyckel för TMDB, som du anger under
  **Inställningar → Metadata**. Utan nyckel behåller filmerna namnen från
  filerna, om inte ett metadatatillägg hittar dem (se Tillägg nedan).
- Du kan stänga av all uppslagning på nätet på samma ställe.

Ett svar som Kinora inte kan läsa, ett fel från tjänsten eller en tjänst som är
för långsam säger inget om objektet. Det förblir ”inte matchat” och nästa
skanning (eller **Uppdatera metadata**) försöker igen, medan de andra objekten
matchas i samma körning. Kinora väntar och frågar igen (högst två gånger) när
en tjänst svarar ”för många förfrågningar” eller misslyckas, och pausar under
tiden förfrågningarna till just den tjänsten. En matchning du har valt själv
byts aldrig ut. Högst 100 medverkande och 20 genrer sparas för ett objekt, och
titlar, beskrivningar och namn kortas vid 4 096 tecken.

Om en matchning är fel öppnar du objektet och använder:

- **Rätta matchning**: sök och välj rätt post. Ditt val behålls, också när du
  uppdaterar.
- **Uppdatera metadata**: hämta uppgifterna igen.
- **Redigera uppgifter**: ändra titel, år, beskrivning och så vidare. Fält du
  ändrar låses, så att uppslagningar aldrig skriver över dem.
- **Välj bilder**: välj en annan affisch eller bakgrund, eller en bildfil.
  Återställ går tillbaka till den automatiska.
- **Slå ihop en dubblett med den här**, **Dela upp i ett eget objekt** och
  flytt av ett avsnitt, för objekt som Kinora har grupperat fel. Rättningarna
  finns kvar efter nya skanningar.

### Bläddra

Bibliotekssidorna har:

- sortering efter titel, datum, år, betyg eller senast spelad;
- filter för osedda, favoriter, 4K och genre;
- en sökruta.

Stora bibliotek läses in medan du rullar. Antalet högst upp är alltid det
fullständiga. Sökrutan i sidofältet (**/** eller **Ctrl+K**) söker i alla
bibliotek på en gång. Den visar de 24 bästa filmerna, serierna, avsnitten och
så vidare och säger hur många som matchar totalt. **Visa fler** lägger till de
nästa 24 i en grupp. Sökrutan på en bibliotekssida visar alla träffar.
Sökningen skiljer inte på stora och små bokstäver eller accenter, inte heller
för `ø`, `æ`, `ß` och `ł` som är egna bokstäver: `soren` hittar *Søren*,
`strasse` hittar *Straße* och `lodz` hittar *Łódź*.

Sökrutan högst upp söker även i **Strömmar** när ett tillägg är anslutet.
Tillägget får söktexten. Open Streams söker hos Cinemeta och kan komplettera
med träffar från Internet Archive. Filmer och tv-serier visas i var sin grupp.
Tryck på en affisch för att välja avsnitt eller källa. För att söka enbart
i ett bibliotek använder du sökrutan inne i biblioteket.

Objektsidorna visar medverkande. Ett namn leder till allt personen är med i.
Ett objekt med flera filer (till exempel en 4K- och en 1080p-kopia) visar varje
version, och du väljer vilken som spelas.

![Ett filmbibliotek: sökning, sortering, genre och filter ovanför ett rutnät med filmer](images/movies.webp)

![En films sida: uppgifter, åtgärder, medverkande och filen med sina spår](images/film.webp)

### Serier och nedladdningar i utvecklingsversionen

Välj **Följ serien** i **Tv-serier**, **Strömmar** eller ett serverbibliotek.
Öppna **Avsnittskalender** från Hem eller Tv-serier. Tryck på klockan för
att få aviseringar i Kinora när nya avsnitt kommer. De sparas för profilen
på den här enheten. Kalendern visar annonserade datum. Det kan dröja innan
ett avsnitt har en spelbar källa.

När du använder appen uppdateras lokala serier efter skanning och annars
varje timme. Med nätuppslag aktiverade uppdateras serverbibliotek varje
timme och strömmade serier var sjätte timme. Appen kontrollerar även
förfallna uppdateringar när du återvänder. Välj **Uppdatera serier**
för en extra kontroll. Sparade datum finns kvar offline.

Under de sista tio sekunderna kan du avbryta nästa avsnitt genom att
välja nedräkningen. Resten av kön finns kvar.

Välj **Spela upp nästa avsnitt** på seriekortet. En påbörjad ström har
förtur. Om nästa avsnitt finns i **Nedladdningar** öppnar Kinora kopian
direkt. Med en aktiv Cast-mottagare kan du fortsätta på samma tv.
I **Strömmar** kan du markera ett avsnitt med bocken eller ändra hela
den valda säsongen. En markering rensar avsnittets sparade position.
Biblioteket och sökningen visar ett gemensamt kort med **Öppna lokal kopia**
när titel, typ och år stämmer och träffen är entydig.

I **Sortera källor** prioriterar **Snabb start** cacheträffar och direktlänkar.
**Originalkvalitet** prioriterar remux och hög upplösning. **Spara batteri**
föredrar filer som sannolikt går att spela direkt. Det är uppskattningar.
Kinora visar skälen vid första träffen, sorterar bort filer märkta med fel
avsnitt och väger in ljudspråket före upplösningen.

I Android används bara wifi för förladdning som standard. Under
**Inställningar → Uppspelning** kan du tillåta källsökning med mobildata
eller även förbereda slutet av torrentfilen där sökindex ofta ligger.
Målet är 2 eller 8 MiB per försök. Metadata och pågående överföringar kan
tillkomma. Byte av serie avbryter förladdningen.

Välj antal (1–3), ljud och undertexter under **Antal avsnitt att ladda ner
efter detta**. Tryck sedan på **Köa nästa avsnitt** vid en HTTPS- eller
BitTorrent-källa. Kön hoppar över sedda och redan köade avsnitt. Den sparar
hela filer och använder språkvalen när spåren finns. Tillfälliga länkar
och privata tilläggslänkar kan inte köas för senare användning.

**Nedladdningar** visar ledigt utrymme. När du startar om appen fortsätter
kön med varaktiga källor. Manuellt pausade hämtningar väntar.

### Reseläge

1. Öppna en serie i **Strömmar** och välj avsnittet du utgår från. Välj
   antal (1–3), ljud och text. Tryck på **Håll nästa 3 avsnitt tillgängliga**
   vid en källa som får sparas. Knappen följer ditt val av antal.
2. Öppna **Nedladdningar → Reseläge** för att se språk, uppskattad storlek
   och ändra lagringstaket (10 GiB från början). På Android kan du kräva
   laddning för reseläget och välja wifi för alla nedladdningar.
3. Välj **Kontrollera inför resan**. Kinora öppnar varje färdig videokopia
   lokalt och kontrollerar första bilden och valda spår. Hämta skadade
   resekopior igen. Saknas språket behöver du välja en annan version.
   Kontrollera igen efter ändringar. Öppna kopian i **Nedladdningar**
   när du saknar nät.

Kön fylls på medan Kinora är öppet. Den hoppar över sedda avsnitt och
räknar med kopior som redan finns. Automatiken använder beständiga HTTPS-
eller BitTorrent-källor från Open Streams och behåller överföringssättet.
RD+, privata tilläggslänkar och tillfälliga adresser ingår inte. En okänd
filstorlek kan stoppa en automatisk hämtning vid lagringskontrollen.

**Sluta fylla på** lämnar befintliga hämtningar kvar. **Ta bort färdigtittade
reseavsnitt** gäller bara automatiska kopior när uppspelningen av kopian
når slutet. Manuella nedladdningar och historik finns kvar. Vid aktiverad
synkronisering hämtar och skickar profilen ändringar när nätet återkommer.
Du får välja vilken position du vill behålla om två enheter har tittat samtidigt.

### Hitta något att se

Öppna **Hitta något att se** från Hem, sökresultaten eller Strömmar. Sök på
exempelvis seriens namn. På Android TV öppnas tangentbordet när du trycker
på OK i sökrutan. Kombinera **Svenskt tal**, **Svensk text**, **Under 45
minuter**, **Tillgänglig offline** och **Fungerar på min tv**. Tryck på
**Spara filter** för att återanvända kombinationen i profilen.

Varje version bedöms för sig. **Uppgifter saknas** visar osäkra träffar.
Språk i Strömmar bygger på källans uppgifter. Öppna avsnittet i Strömmar
för att läsa in de senaste källorna. För nedladdningar fyller resekontrollen
i spårinformationen. Tv-filtret uppskattar stöd utifrån Android TV:s avkodare,
skärm och kända filuppgifter. Välj ett kort och sedan version och källa.
Servern använder sin förvalda version. Strömmar hämtar aktuella länkar.

Med miniatyrbilder aktiverade kan Kinora visa en bild vid spolning med
fjärrkontrollen eller över tidslinjen. När en bild saknas visas tiden.
Använd Tillbaka för att återgå till samma kort med filtren kvar.

## Samlingar, spellistor och kön

- **Samlingar** är handplockade, eller *smarta* samlingar som bestäms av regler
  (typ, genre, år, osedda, favoriter, 4K). Filmserier från TMDB eller
  NFO-filer dyker upp av sig själva. En smart samling eller spellista visar och
  spelar högst 1000 objekt; sidan säger till när fler matchar. När reglerna
  inte går ihop (ingen regel alls, ett första år efter det sista, ett maxantal
  över 1000) säger dialogrutan vad som är fel och inget sparas.
- **Spellistor** kan blanda objekt från biblioteket med lösa filer och
  strömadresser. De kan också vara smarta, och du kan importera och exportera
  dem som M3U/M3U8. En exporterad spellista går att importera igen på samma
  dator, också med filer på en delad nätverksmapp så länge de finns kvar i
  biblioteket.
- **Kön:** när du spelar ett avsnitt läggs resten av serien i kön, och när du
  spelar en låt läggs resten av albumet dit. Använd *Spela härnäst* och *Lägg
  till i kön* för att ändra den. Du kan också ordna om den, blanda den eller
  upprepa ett objekt eller hela kön.

## Delade mappar på nätverket

På sidan **Nätverk** lägger du till en sparad plats. Det kan vara en delad
SMB-mapp (från en NAS, Windows eller Samba) eller en WebDAV-mapp (Nextcloud
eller en annan webbmapp).

- **Testa anslutningen** kontrollerar uppgifterna innan du sparar dem.
- Lösenord sparas i systemets nyckelring, aldrig i Kinoras databas.
- Du kan bläddra och spela upp filer utan att montera mappen.
- **Lägg till i bibliotek** gör en delad mapp till en del av ett bibliotek. Den
  skannas om enligt ett schema (normalt varje timme, Inställningar →
  Bibliotek), eftersom delade mappar inte berättar när något ändras.

Mediaservrar på nätverket som använder DLNA/UPnP visas också där. Du kan
bläddra i dem och spela upp från dem, men inte lägga till dem i ett bibliotek.

Testat med Samba 4, WsgiDAV och minidlna på Linux, men inte än med en delad
mapp från Windows eller en NAS. WebDAV stöder bara enkel autentisering, så
använd `https://` utanför ett hemnätverk du litar på.

## Kinora på andra enheter: mediaservern

`kinora-server` delar ditt bibliotek med andra datorer. Du sköter den från
kommandoraden på datorn där biblioteket finns:

```bash
kinora-server add-user Ada --admin    # frågar efter ett lösenord (minst 8 tecken)
kinora-server                          # svarar på http://127.0.0.1:8686
```

På en annan dator öppnar du Kinora och väljer **Nätverk → Kinora-servrar →
Lägg till server**. Ange serverns adress och kontot. Sedan kan du:

- bläddra i serverns bibliotek och spela upp därifrån, antingen direkt eller i
  lägre kvalitet för långsamma anslutningar;
- ladda ner kopior att titta på utan nät (**Nedladdningar**). Var du slutar
  skickas tillbaka till servern.

Servern lyssnar bara på sin egen dator tills du startar den med
`--allow-lan --bind 0.0.0.0:8686`. Den vägrar tills det finns en administratör
med lösenord. Den använder inte HTTPS, så ha den bara på hemnätverket och öppna
aldrig dess port mot internet. Den sista administratören går inte att ta bort,
så någon kan alltid sköta servern. Andra kommandon: `set-password`,
`delete-user`, `list-users`. Adresserna den svarar på beskrivs i
[SERVER_API.md](SERVER_API.md), för skript och andra klienter.

Servern kan också köras för sig själv, till exempel på en **Raspberry Pi** med
en USB-disk eller en monterad delad mapp. Då sköter och skannar den sina
bibliotek själv (`add-library`, `scan`, `serve --scan-every 60`), slår upp
titlar, beskrivningar och bilder på nätet (`match`,
`serve --scan-every 60 --match`; serier via TVmaze, filmer bara med din egen
TMDB-nyckel) och körs som en tjänst. Med `--hw-encoder auto` kodar servern med
grafikhårdvaran där det fungerar, annars med processorn.
[RASPBERRY_PI.md](RASPBERRY_PI.md) går igenom det steg för steg.

### Jämför visningshistorik med Trakt eller AniList (v3.9)

Öppna **Inställningar → Strömmar → Visningshistorik** i appen. Båda
kopplingarna är frivilliga. Du behöver ett eget konto och ett klient-id.
Ange aldrig en klienthemlighet.

- **Trakt**. Registrera en app hos [Trakt](https://app.trakt.tv/settings/apps)
  med omdirigeringsadressen `urn:ietf:wg:oauth:2.0:oob`. Ange klient-id
  och begär en kod. Ange koden på [Trakt](https://auth.trakt.tv/activate)
  och håll dialogen öppen tills kontonamnet visas.
- **AniList**. [Registrera en klient](https://anilist.co/settings/developer)
  med adressen `https://anilist.co/api/v2/oauth/pin`. Ange klient-id,
  välj **Hämta åtkomstkod till AniList**, godkänn och klistra in koden i appen.

Välj en film eller säsong från biblioteket eller Strömmar. Trakt använder
IMDb-id för uppslag. Ange en länk eller ett id till exakt rätt säsong
på AniList. Kontrollera särskilt att avsnitt 1 motsvarar samma avsnitt.
Välj **Jämför historik**. Granska namnen och avsnitten. Välj sedan vilket
håll du vill uppdatera åt. Jämförelsen gäller i tre minuter och kan användas
en gång. Vid avbrott kan du jämföra på nytt.

Påbörjade avsnitt behåller sin position. Kinora lägger till markeringar
för sedda titlar. Trakt får även visningsdatum vid export. AniList får
antalet sedda avsnitt i följd och status. Luckor, specialavsnitt och
filer med flera avsnitt förs aldrig över som en sammanhängande säsong.
Ingen automatisk rapportering sker under uppspelning. Åtkomsten sparas
per profil i enhetens nyckelring. **Koppla från** tar bort den lokalt.
Återkalla även behörigheten hos tjänsten för att avsluta åtkomsten där.

### Profiler, parkoppling och tittarhistorik i utvecklingsversionen

Under **Inställningar → Gränssnitt → Lokal profil** kan du skapa en profil
eller välja en befintlig. Kinora startar om vid bytet. Huvudprofilen behåller
ditt bibliotek. Varje profil har egna inställningar, hämtningar och historik.
Välj vilka rader som ska visas på din hemskärm och i vilken ordning.

**Rekommenderat för dig** använder historik och favoriter i den aktuella
profilen. Kinora jämför bland annat genre, medverkande, år och titlar.
För Strömmar kan appen återanvända offentliga uppgifter från Open Streams
som redan visats. Ingen tittarlista skickas till katalogen. Högst 320
titlar sparas i upp till 30 dagar. Dölj raden för att rensa den cachen.

Välj **PIN-kod för profilen → Skapa PIN-kod** om du delar enheten.
Använd 4–8 siffror och upprepa dem. Välj **Lås och starta om** när
du lämnar över enheten. Vid nästa start kan en annan tittare välja
sin befintliga profil. I tv-appen går det att ange koden med fjärrkontrollen.
Det krävs rätt kod för att byta eller ta bort den. Efter fem felaktiga
försök tar det 30 sekunder innan det går att försöka igen. Efter åtta
felaktiga försök är väntetiden fem minuter.

Låset gäller lokalt i appen. Filer på enheten är fortfarande läsbara
för den som har åtkomst till dem. Tänk på att **Titta härnäst** på
Android TV kan visa titlar utanför appen om du uttryckligen aktiverat det.
Koden följer inte med vid synkronisering eller säkerhetskopiering av biblioteket.

1. Öppna **Nätverk** på en redan inloggad enhet. Välj nyckeln vid din
   Kinora-server och sedan **Parkoppla en enhet**. Håll dialogrutan öppen.
2. Välj **Lägg till en Kinora-server** på den andra enheten, ange samma
   serveradress och välj **Använd parkopplingskod**. Läs in en QR-bild
   eller skriv in engångskoden inom två minuter. Den ger tillgång till
   samma konto. Använd en betrodd server och helst HTTPS.
3. Under **Enheter och synkronisering** kan du återkalla andra enheters
   inloggningar. Slå på **Synkronisera tittandet i Strömmar** på båda
   enheterna om du vill fortsätta där du slutade. Det kräver en server
   som också har den nya funktionen.

### Fortsätt på en annan skärm

Synkronisering av Strömmar är avstängd från början. Varje profil kan välja
ett konto. Uppdatera servern och båda apparna. Aktivera synkronisering på
båda enheterna enligt stegen ovan.

**Direktbyte från 4.1.4** kräver samma konto på Kinora Server och två
uppdaterade appar. För serverns egna filmer och avsnitt behövs ingen
synkronisering av Strömmar.

1. Öppna Kinora i förgrunden på den andra enheten, lås upp rätt profil och
   stoppa eventuell uppspelning. Under **Enheter och synkronisering → Den här
   skärmen** kan du välja exempelvis **Vardagsrums-tv** eller **Min mobil**.
   Där kan du också stänga av mottagning.
2. Välj **Fortsätt på en annan skärm** i spelaren och välj mottagaren.
   Om listan är tom, vänta några sekunder och välj **Uppdatera**.
3. Kontrollera konto, titel och avsnitt på mottagaren och välj **Fortsätt
   här** eller **Avböj**. Mottagaren använder en egen tillgänglig källa och
   förbereder videon pausad. När bilden och spåren är klara pausar den första
   enheten och skickar den sista tiden. En pausad film förblir pausad.

Servern förmedlar enhetsval, titel-id, avsnitt, utgåvemarkörer, tidsuppgifter,
pausläge, språkval och fördröjningar. Varje enhet behåller sina egna privata
länkar och nycklar. Om rätt utgåva eller spår saknas kan du fortsätta på
den första enheten. Försvinner kontakten precis när uppspelningen tas över
bör du kontrollera den andra skärmen innan du trycker på Spela igen.

**Skicka bara positionen** finns kvar för manuellt byte. Vid Cast och med
en äldre server används det manuella bytet direkt. Öppna då samma titel på
den andra enheten och välj vid behov en källa. Under **Enheter och
synkronisering** kan du välja **Synkronisera nu**. Om båda enheterna har
ändrat positionen får du välja **Den här enheten** eller **Server**.
Du kan stänga frågan och välja senare.

Kinora jämför upp till 150 aktuella filmer och avsnitt när appen får fokus,
nätet återkommer och ungefär en gång i minuten. Från version 4.0 meddelar
servern också andra anslutna enheter på samma konto när positionen ändras.
Pausa på tv:n innan du stänger av och vänta tills rätt tid syns på mobilen.
Då hinner den sista sekunden sparas. Servern får titelns id,
tidsuppgifter och tittarstatus. Uppspelningslänkar och inloggningsuppgifter
stannar på enheten. För filmer i serverns eget bibliotek sparas positionen
på serverkontot även när synkronisering av Strömmar är avstängd.

Om du tittar på tv via hemmaservern och vill fortsätta på datorn, öppna
**Tv-fjärrkontroll**, pausa och vänta tills rätt tid visas. Avsluta
Cast-uppspelningen och öppna samma avsnitt på datorn med samma serverkonto.
Välj samma klippning om du byter källa. För att få med språkvalen för
Strömmar aktiverar du även **Synkronisera kö, språk och undertextval**
på båda enheterna. Den nya filen måste innehålla motsvarande spår.

### Titta i webbläsaren och tillsammans

Öppna [Kinora Server](LINUX_SERVER.md) i en webbläsare via HTTPS. Logga in
och välj **Bibliotek**. Tillåt kakor från servern så att spelaren kan hämta
videon. Du kan söka, fortsätta titta och välja ljud och undertexter.
**Original** kräver att webbläsaren kan spela filen. **Server · automatisk**
låter servern anpassa videon. Ett ljudbyte eller en bildbaserad undertext
kan också starta konvertering.

1. Starta en film eller ett avsnitt och välj **Titta tillsammans**. Dela
   rumskoden privat med de som ska vara med.
2. De andra loggar in på samma server, väljer **Bibliotek → Gå med i ett
   rum** och anger koden. Välj **Starta uppspelning** om webbläsaren frågar.
3. Värden styr uppspelning, paus, hastighet och position. Var och en kan
   ändra ljud, text och kvalitet. Använd olika konton för egen historik.
4. Välj **Lämna rummet** för att titta vidare på egen hand. När värden
   väljer **Avsluta rummet** pausas uppspelningen för gästerna.

Ett rum har plats för åtta personer inklusive värden. Om värden tappar
kontakten väntar gruppen efter sex sekunder och rummet stängs efter
90 sekunder. Ett rum kan vara öppet i upp till åtta timmar.

### Profilens kö och val av version

Öppna en film eller ett avsnitt i Strömmar och välj **Lägg till i profilens kö**.
På hemskärmen kan du ändra ordningen eller ta bort en post. **Nästa avsnitt
från Streams** utgår från avsnittslistan och vilka avsnitt du har sett.
**Välj version** visar lokala klippningar, hämtade filer och sparade källor
för samma avsnitt. Kinora kontrollerar IMDb-id eller en entydig kombination
av titel och årtal samt säsong och avsnitt. Vid större skillnad i speltid
får du bekräfta var du vill fortsätta.

Aktivera synkronisering av tittarpositioner i **Enheter och synkronisering**
och därefter **Synkronisera kö, språk och undertextval** på samma konto på
båda enheterna. Då följer även avsnittslistor, språkordning, ljudspårstyp
och val av tvingade undertexter eller text för hörselskadade med.
Sökvägar, källadresser och leverantörsnycklar stannar på enheten.
Om två enheter har ändrat samma position offline får du välja vilken tid
du vill behålla. Manuell markering som sett eller osett har företräde
framför äldre uppgifter.

### Casta från hemmaservern

Spela en fil från den parkopplade serverns bibliotek. Öppna **Casta till
Chromecast**, välj **Automatisk** och välj servern under **Spela från**.
Servern kan öppna originalfilen vid din position även om du har begränsat
upplösningen på telefonen. Välj originalkvalitet på telefonen om du vill
välja ett annat ljudspår eller en inbäddad undertext innan du castar.
Med **Den här enheten** styr telefonen uppspelningen för källor som stöds.
Tv:n behöver nå servern direkt och servern behöver FFmpeg.

Med **Automatisk** kan servern skicka H.264 upp till 1080p och HEVC
upp till 2160p med originalbilden. Om tv:n avvisar videon eller fastnar
under uppspelningen försöker servern koda om den till H.264 från den
senast bekräftade positionen. Det kräver en fungerande kodare på servern.

När **Tv-fjärrkontroll** visas kan du stänga Kinora. Öppna appen igen
på en parkopplad enhet med samma konto och tryck på **Tv-fjärrkontroll**
för att pausa, spola eller stoppa. Uppspelningen fortsätter om du stänger
fjärrkontrollen. Servern sparar positionen och går vidare i kön för filer
från det egna biblioteket. Extern text och upp till tio sekunders
ljudförskjutning stöds. Från serverversion 3.6 kan du byta ljud och
undertexter, även inbrända bildspår, i fjärrkontrollen. Om du aktiverar
förladdning läser servern upp till 2 MiB av nästa fil i bibliotekskön
under den sista minuten.

### RD+ och publika torrents via hemmaservern

Parkoppla en betrodd server under **Nätverk**. Välj **Automatisk** och
servern under **Spela från** för en källa som stöds. Servern spelar
den valda strömmen. Nästa avsnitt som kräver åtkomst till leverantören
behöver telefonen.

**RD+** kräver en direktlänk från Real-Debrid, även för en cachad träff
från ett kompatibelt Stremio-tillägg. Anslut via HTTPS med
[en lokal proxy](LINUX_SERVER.md#rd-over-https) och använd samma publika
IP-adress för servern och telefonen. Servern får en tillfällig länk.
API-nyckeln stannar i appen. Om länken löper ut väljer du en ny källa via
**Tv-fjärrkontroll** för att fortsätta på samma position i en katalogtitel
som stöds.

Starta servern med `--allow-torrent-cast` för publika torrents.
Andra deltagare kan se serverns IP-adress.

**BitTorrent** kräver en publik torrent med tillgängliga deltagare. Appen
skickar filindex, infohash och torrentens publika filmetadata. Servern
söker deltagare via DHT och lagrar hämtade delar tillfälligt. Privata
torrents och källor som kräver en särskild tracker får spelas via telefonen.
Kinora växlar aldrig från RD+ till BitTorrent vid ett serverfel.

### Hämtningar via wifi

På Android finns **Hämta bara via wifi** under **Hämtningar**. När wifi
försvinner köas hämtningen och fortsätter när wifi återkommer medan appen
är öppen. Efter omstart kan du behöva starta om en pausad hämtning manuellt.

## Tillägg

Tillägg ger nya funktioner utan att Kinora självt ändras. I dag kan de vara
*metadatatillägg*: de hittar titlar, år, beskrivningar, genrer och affischer
från källor som Kinora inte känner till. Resultaten visas i **Rätta
matchning**, och tilläggen tillfrågas i den automatiska matchningen när Kinoras
egna källor inte hittar något. *Undertexttillägg* hittar undertexter till det
som spelas: välj **Hitta undertexter…** i spelarens undertextmeny, kontrollera
titeln och ladda ett av resultaten. En undertext du laddar sparas och laddas
igen nästa gång filen spelas. *Åtgärdstillägg* lägger till åtgärder i menyn
**Tilläggsåtgärder** på en titels sida. En åtgärd kan visa ett meddelande eller
föreslå en webbsida. Kinora visar adressen först och öppnar den i webbläsaren
bara om du väljer **Öppna länk**.

Använd **Sortera källor** för att visa RD+-träffar, troliga Chromecast-träffar,
direktlänkar eller mindre filer först. Ditt val sparas på enheten. Du kan
fortfarande filtrera på kvalitet. En sparad källa har förtur när du fortsätter
titta. En RD+-träff kan ha blivit inaktuell.

**Open Streams** följer med Kinora. Öppna **Strömmar** och välj
**Installera**. Det körs inuti appen, utan server,
dator eller terminal. Det skickar förfrågningar till Internet Archive,
torrentsajter och sidorna du lägger till, och med BitTorrent kan andra som
delar samma fil se din IP-adress. Finns det flera filmer i en torrent laddas bara
den du väljer ner.

I **Strömmar** söker fältet ovanför flikarna bland både filmer och tv-serier.
Resultaten visas i två grupper. Välj en flik för att söka enbart bland filmer
eller serier i flikens eget fält. Rensa den gemensamma sökningen med krysset
för att återgå till den senaste fliksökningen.

Vid automatisk uppspelning försöker Kinora behålla det ljudspråk du
lyssnade på, även när du castar. Appen använder filnamnet som ledtråd
och kontrollerar ljudspåren innan nästa avsnitt börjar. Om alla spår är
språkmärkta och inget matchar provar Kinora en annan källa när det går.
Saknas språket även i sista filen förblir den pausad.
Du kan trycka på Spela eller välja en annan källa.

**Förladda nästa avsnitt** är på som standard under **Inställningar →
Uppspelning** när automatisk uppspelning är aktiverad. Under de sista
90 sekunderna (högst sista femtedelen av avsnittet) letar Kinora efter
en liknande källa. Vid lokal BitTorrent-uppspelning kan appen också
börja hämta början av nästa video och indexdata nära slutet. Det använder
extra surf och andra fildelare kan se din IP-adress. Paus, buffring eller
ett hopp tillbaka utanför tidsintervallet avbryter förladdningen.
Vid okänd eller för liten buffert väntar Kinora med att hämta video.
Under de sista fem sekunderna kan Kinora öppna en direkt HTTPS-fil eller en
tillgänglig RD+-fil. På Android kräver det wifi, även om du har tillåtit
några MiB mobildata för torrenter. Det skapas ingen ny RD-överföring.
Stäng av reglaget om du vill vänta tills avsnittet är slut.

Öppna **Inställningar → Strömmar → Stremio-tillägg**. För att
använda Torrentio ansluter du Real-Debrid och väljer **Aktivera Torrentio med Real-Debrid**.
Kinora skickar då din personliga API-nyckel för Real-Debrid till
torrentio.strem.fun i webbadressen. Aktivera bara om du litar på tjänsten.
Du behöver varken DMM-nyckel eller StremThru. Ta bort tillägget med papperskorgen.

För en annan leverantör klistrar du in den konfigurerade HTTPS- eller
Stremio-länken till manifestet och väljer **Installera tillägg**. Kinora sparar
länken i enhetens nyckelring. När du öppnar en titel eller Kinora förbereder
nästa avsnitt får kompatibla installerade tillägg IMDb-id och avsnittsnummer.
Tilläggen lägger till källor i den befintliga katalogen. Kinora stöder
videofiler via HTTPS och infohashar för BitTorrent. Anpassade HTTP-huvuden
och spellistor stöds inte.

Kinora visar träffarna allt eftersom tilläggen svarar. **RD+ · Rapporterad**
är en uppgift från leverantören. **RD+ · Verifierad** visar att den valda
källan är aktiv i spelaren. Om en länk löper ut kan Kinora begära en ny
för samma fil. Om storleken eller filhuvudet ändrats avbryts försöket.
Kinora startar aldrig en lokal torrent som reserv efter ett RD-fel.

Om öppningen dröjer, eller om videon buffrar i helskärm på Android, visas
**Välj en annan källa** efter tre sekunder. Välj en fil för samma avsnitt.
Kontrollera positionen om spelaren varnar för en annan klippning.

Torrentios träffar med **RD+** visas först under **Källor**. Välj **RD+** för
att filtrera på cacheträffar och välj vid behov en upplösning. Tillägget
hämtar länken till filen vid uppspelning. En träff kan vara inaktuell.
När du väljer en RD+-träff från Torrentio startar Kinora ingen lokal torrent.

Anslut ditt konto under **Inställningar → Strömmar → Real-Debrid**
och välj **Aktivera RD+**. Fyll i en sponsornyckel för Debrid Media Manager
om du har en. Då skickas torrenternas hashvärden och DMM-nyckeln till DMM.
Med tomt fält skickas i stället hashvärden och din personliga API-kod för
Real-Debrid till **stremthru.13377001.xyz**. Spara med tomt fält för att byta
från DMM till StremThru. Nycklarna sparas i enhetens nyckelring.
**Stäng av RD+** tar bort inställningen och en eventuell DMM-nyckel.

Välj **RD+** under **Källor → Kvalitet**. Du kan också välja en upplösning.
För DMM och StremThru gäller märket hela torrenten. En träff kan vara inaktuell eller sakna just ditt
avsnitt. En källa utan träff kan fortfarande fungera. Kontrollen lägger inte
till något på kontot. **Spela via Real-Debrid** söker bland högst 150
överföringar och granskar högst fyra matchande överföringar i detalj.
Finns rätt fil med en egen länk återanvänder Kinora den. Om sökningen
slutförs utan träff kan ett manuellt val lägga till magnetlänken på kontot.
Om tjänsten nekar åtkomst eller begränsar anrop avbryts försöket.
När du byter titel avbryts den pågående sökningen.
Vid automatisk uppspelning via Real-Debrid prioriteras cacheträffar bland
källor som matchar ljudspråket lika bra. Kinora väljer högst en magnetlänk
per avsnitt via Real-Debrid.

För att installera ett annat tillägg öppnar du **Tillägg → Installera tillägg…** och
väljer dess mapp. Dialogrutan visar vad tillägget är och vilka webbadresser det
vill kontakta.

- **Inget är tillåtet förrän du kryssar i det.**
- Ett tillägg kan inte läsa eller skriva dina filer alls.
- Det kan bara kontakta de värdar du har tillåtit.
- Varje anrop det gör har gränser för tid, minne och antal förfrågningar.

Du kan stänga av eller ta bort ett tillägg på samma sida.

## Inställningar

Öppna **Inställningar** längst ner i sidofältet.

### Gränssnitt

Välj och ordna rader under **Avsnitt på startsidan**. **Utvalt** hämtar en
spelbar titel från synliga rader. Lokala titlar och redan hämtade avsnitt
går att spela offline. **Nytt från serier du följer** visar det första
osedda avsnittet även när en ny säsong släppts. Historik och sparade titlar
finns kvar när du döljer en rad. Slå på **Dölj avslöjanden** för att
dölja bilder och beskrivningar för avsnitt du inte har sett klart.

- **Språk:** engelska eller svenska. Hela gränssnittet byter på en gång, men
  titlar och beskrivningar av dina medier ändras inte.
- **Tema:** mörkt, ljust eller som systemet.
- **Affischstorlek.**
- **Minska rörelse:** stänger av animationer. Kinora följer också systemets
  inställning för minskad rörelse.

### Uppspelning

Med **Hoppa över intron automatiskt** hoppar spelaren över markerade
intron en gång per uppspelning. Funktionen är av från början.
Eftertexter och uppskattade hopp kräver alltid ett knapptryck.

- **Hårdvaruavkodning:** normalt automatisk. Stäng av den om en film får fel
  färger eller hackar.
- **Videovisning:** spelarens eget fönster, eller inbäddad på sidan **Spelas
  nu** (experimentellt).
- **Volym**, **Hoppsteg** (för piltangenterna) och **Föredragna ljudspråk**.
- **Fortsätt efter** och **Markera som sedd vid:** hur mycket av en fil som
  måste ha spelats, i procent.

### Undertexter

- Under **Föredragna språk** väljer du **Lägg till språk…** och väljer ett
  eller flera språk. Flytta upp ett språk med pilen eller ta bort det med
  krysset. Vid automatiskt val provar Kinora språken uppifrån och ner.
- Du kan ändra typsnitt, storlek, färger, bakgrund och placering medan du tittar.
  Vissa spår styr själva hur texten visas. Välj **Andra undertexten** i
  spelaren för att visa ytterligare ett språk. Kinora lägger det vid motsatt
  kant när det går. Äldre versioner av mpv väljer själva placeringen. Kinora
  minns språkvalen per serie och profil. Ett påbörjat avsnitt kan behålla
  sitt tidigare förstaval.
- Under **Undertexter på nätet** väljer du vilka aktiva tillägg som ska få
  söka. När du öppnar **Hitta undertexter…** kan tilläggen få titel,
  avsnitt, filnamn och föredragna språk. Träffarna visas efter hand.
  En bock visar att filnamnet matchar. Välj **Ladda som andra undertext**
  för att behålla det första spåret synligt.
- Öppna **Synkronisering och översättning** i spelarens undertextmeny och
  välj **Synka mot ljudet** under en scen med dialog. Granska förslaget och
  välj **Använd fördröjningen**. Jämförelsen görs på enheten och använder
  upp till 100 sekunder. Manuell justering fungerar även för bildbaserad
  text. En fast fördröjning kan inte rätta till skillnader i klippningen.
- Maskinöversättning är frivillig. Ange adressen till en LibreTranslate-tjänst
  du litar på som tar emot flera textrader åt gången utan API-nyckel.
  Använd HTTPS eller HTTP på localhost. Välj **Skicka text och översätt**
  för att skicka undertextens repliker för översättning till svenska.
  För inbäddade spår kan Kinora behöva hämta hela videon. En separat
  undertextfil sparar surf. Översättningen sparas som WebVTT för profilen.
  Välj **Avbryt** för att stoppa fler anrop. Ta bort adressen för att stänga
  av översättning.
- Under **Ljudläge** i ljudmenyn kan du välja **Tydligare dialog** eller **Nattläge** på
  enheter som stöder det. Välj **Originalljud** för att stänga av effekterna.

### Strömmar

Under **Real-Debrid** kan du ansluta eller koppla från ditt konto, bläddra
bland dina torrenter och hantera RD+. Under **Stremio-tillägg** kan du
aktivera Torrentio, installera tillägg med en manifestlänk och ta bort dem.
Gå tillbaka till **Strömmar** i huvudmenyn för att se källorna för en film
eller ett avsnitt.

### Sidor du lägger till

Anslut till Open Streams under **Strömmar** och öppna sedan **Inställningar → Sidor du lägger till**.
Välj **Lägg till sida** och ange namn och adress. Testa sidan och spara den.
Här kan du också redigera och ta bort sparade sidor. Välj sidans namn i
**Strömmar** för att bläddra bland filmerna.

### Bibliotek

- **Bevaka mappar**, **Skanna vid start**, **Skapa miniatyrbilder** och
  **Skanna om nätverksmappar**.
- Lägg till ett bibliotek, lägg till eller ta bort dess mappar, skanna det
  eller ta bort det. Dina filer rörs aldrig när du tar bort ett bibliotek.
  Platserna där du slutade och favoriterna i det försvinner, men
  visningshistoriken finns kvar.

### Metadata

- **Slå upp metadata på nätet:** avstängt håller Kinora helt utan nät.
- **Språk** för titlar och beskrivningar, till exempel `en-US` eller `sv-SE`.
- **API-nyckel för TMDB**, som behövs för filmer (se
  [Metadata och bilder](#metadata-och-bilder)).

### Kortkommandon

Alla tangenter som Kinora reagerar på. De går inte att ändra än.

### Data och säkerhetskopiering

Var dina data finns, säkerhetskopior och export av visningshistoriken: se
[Dina data](#dina-data).

### Om

Slå på **Mät starttider för strömmar och casting**. Öppna en källa eller
starta casting och gå tillbaka hit för att se tiden det tog för spelaren
eller tv:n att ta emot begäran. Buffringen kan fortsätta efteråt. Bara de
senaste 20 lyckade mätningarna finns i minnet. De rensas när du stänger av
mätningen eller avslutar appen.

Öppna **Vad händer med uppspelningen?** med pulssymbolen i spelaren
eller i Cast-vyn. Vid buffring ser du vad Kinora kan avgöra och får ett
råd även om mätningen är avstängd. Om uppgifter saknas kan Kinora inte
alltid avgöra om det är källan, kodaren eller tv:n som dröjer.

När mätningen är på visas en tidslinje för det senaste försöket, med
högst 32 händelser. För video i appen räknas tiden från trycket på
**Spela** till den första avkodade bilden. Vid automatiskt källval ingår
väntan på leverantören. Vid casting börjar en ny tidslinje när du väljer
mottagare. Anslutning och förberedelse av video kan pågå samtidigt.
Tv:n rapporterar när uppspelningspositionen börjar röra sig. Exakt när
första bilden syns på tv:n går inte att mäta. Vid serverstyrd casting kan
Kinora Server 4.1 även visa om kodaren är upptagen och hur lång tid det
tog att koda det första videosegmentet.

Välj **Granska anonym felsökningsrapport…** under **Inställningar → Om**.
Rapporten är en ögonblicksbild. Öppna den igen för att ta med senare
händelser. **Kopiera anonyma mätvärden** kopierar tidslinjen, tider,
antal fel och uppspelningssätt till urklipp. Med **Spara
anonym felsökningsrapport…** skapar du en JSON-fil med samma uppgifter
samt appversion, operativsystem och processorarkitektur. Välj ett ledigt
filnamn. Båda rapporterna utelämnar titlar, sökvägar, adresser, nycklar,
feltexter och enhetsnamn. Inget skickas till Kinora.

Versionen, licensen och varifrån metadata kommer.

## Dina data

Allt Kinora vet finns i en enda mapp, som du kan flytta med miljövariabeln
`KINORA_DATA_DIR`:

| System | Mapp från början |
| --- | --- |
| Linux | `~/.local/share/kinora` |
| Linux (Flatpak) | `~/.var/app/io.github.felixarvid2.Kinora/data/kinora` |
| macOS | `~/Library/Application Support/app.Kinora.Kinora` |
| Windows | `%APPDATA%\Kinora\Kinora\data` |

Mappen `cache` kan du ta bort när som helst; den byggs upp igen.

Under **Inställningar → Data och säkerhetskopiering** kan du:

- **Säkerhetskopiera** bibliotekets databas och kontrollera att kopian är hel.
- **Återställa** en säkerhetskopia. Den kontrolleras först och används nästa
  gång Kinora startar. Biblioteket den ersätter sparas i mappen `backups`.
- **Exportera** visningshistoriken som CSV eller JSON. CSV-filen har en rad per
  uppspelning med kolumnerna `started`, `ended`, `title`, `location`,
  `position_seconds`, `duration_seconds` och `completed`: tider i UTC, sekunder
  med en decimal och tomt när de är okända, och `completed` som `true` eller
  `false`. Ett komma, citattecken eller en radbrytning i en titel eller sökväg
  stannar i sin cell. Ett värde som ett kalkylprogram skulle köra som en formel
  (som börjar med `=`, `+`, `-` eller `@`, också efter mellanslag, eller med en
  tabb eller radbrytning) skrivs med ett inledande `'`, så att det visas som
  text. Apostrofen är en del av cellen. JSON-filen har samma rader, och alla
  program som läser JSON kan läsa den.

## När något går fel

- **Loggar** skrivs till mappen `logs`, en fil per dag. Starta Kinora med
  `RUST_LOG=info,kinora=debug` för fler detaljer.
- **En film behåller sitt filnamn:** lägg till en TMDB-nyckel (Inställningar →
  Metadata), använd Rätta matchning eller kontrollera att uppslagning på nätet
  är på.
- **Objekt på en delad nätverksmapp visas som saknade:** mappen gick inte att
  nå vid den senaste skanningen. Objekten finns kvar i biblioteket och kommer
  tillbaka vid nästa skanning när mappen går att nå. Testa anslutningen på
  sidan Nätverk visar varför den inte går att nå.
- **Kinora tar en halv minut att öppna (Linux):** i en fönsterhanterare utan
  stöd för skrivbordsportaler (i3, sway och liknande) kan
  `xdg-desktop-portal` starta men aldrig svara, och GTK väntar på den vid
  start, som för alla GTK-program. Installera ett sådant stöd
  (`xdg-desktop-portal-gtk`, eller `-wlr` för sway) eller ta bort
  `xdg-desktop-portal`.
