# Kinora 3.0.0-rc.1 · Fortsätt på valfri skärm

[Godkännandekrav](../ROADMAP.sv.md#v30--fortsätt-på-valfri-skärm) · [Testmetoder och mätningar för v2](V2_VALIDATION.sv.md)

## Prov för testgruppen

Använd ett testbibliotek och säkerhetskopiera databasen på varje enhet.
Anteckna version, plattform, antal bibliotek, köordning och en påbörjad titel.
Uppdatera både appen och servern. Installera samma Android-variant ovanpå
den gamla. Om Android kräver att du avinstallerar, avbryt så att du behåller
appens data. Lägg säkerhetskopian utanför appens lagring.

1. Anslut telefonen och datorn till samma serverkonto. Aktivera synkronisering
   av både tittarposition och språkval för Strömmar. Lägg till två avsnitt
   i kön. Använd en källa som har engelskt ljud och svensk text.
2. Starta på Android. Vid 12 minuter väljer du hemmaservern under **Spela från**
   och automatisk kvalitet. Kontrollera scenen på tv:n och stäng telefonappen.
3. Bryt medieleveransen i fem sekunder. Kontrollera att bild och text kommer
   tillbaka inom tio sekunder. Prova även med en utgången länk och välj en
   annan källa för samma avsnitt och klippning. Vid RD+ kan du behöva öppna
   telefonappen för att förnya länken.
4. Pausa vid 29 minuter och avsluta Cast. Fortsätt på Linux med samma konto.
   Första bilden ska ligga inom en sekund från den sparade positionen.
   Kontrollera att nästa avsnitt startar på engelska med svensk text, även
   om spåren ligger i en annan ordning. Kontrollera att avsnittet räknades
   som sett en gång.
5. Upprepa tre gånger i följd per profil med två profiler. Använd olika
   avsnitt för varje omgång. Kontrollera att den andra profilens kö och
   status är oförändrade. Kör även utan hemmaserver med telefonen kvar
   som sändare. Då behöver telefonappen vara igång.
6. Starta om, kontrollera bibliotek, kö, språk och position. Ändra kön,
   återställ säkerhetskopian och starta om igen. Jämför med anteckningarna.

Emulatorer, virtuella maskiner, lokala medier och simulerad Cast räcker.
Rapportera vilket steg som avvek, förväntad och faktisk tid, källtyp och
om telefonen eller servern sände. Utelämna länkar, API-nycklar och privata
filnamn. Kontrollera att du kan upprepa flödet utan dataförlust eller manuell omstart.

## Vad de automatiska proven mäter

[Skärmbytestestet](../scripts/test-screen-transfer.py) kör tre avsnitt per
konto med två separata inloggningar. I CI använder Pixel 6-emulatorn den
installerade Android-appen och dess kommandon. Den stänger appen efter att
servern fått bekräftelse från den simulerade Cast-mottagaren. Lokalt kan en
API-klient ersätta telefonen. Båda använder Kinora Server och Kinoras
Linuxspelare med libmpv utan fönster.

Testet använder en genererad timslång tidslinje. Det går direkt mellan
kontrollpunkterna. Mottagaren avkodar färgmarkörer och kontrollerar svensk
WebVTT vid 12 och 29 minuter. Den väntar fem sekunder med att hämta media
medan kontrollanslutningen är kvar. När sessionen avslutas ska den gamla
medielänken ge HTTP 404. Linuxspelaren hämtar position och språk via
testklienten, öppnar en lokal kopia och spelar slutet av avsnittet.
Nästa fil har franskt ljud först. Testet kontrollerar valt ljud och text,
antal visningar och den andra profilens status. Ett separat prov testar
förnyelse av en simulerad RD+-länk över HTTPS.

Kör från projektroten på en isolerad Linuxvärd med FFmpeg, OpenSSL, libmpv,
jq och ledig TCP-port 8009. Sätt `LAN_IP` till värdens privata IPv4-adress.

```sh
cargo build --locked -p kinora-server
cargo test --locked -p kinora-playback --test mpv_playback --no-run --message-format json > /tmp/kinora-player.json
player=$(jq -r 'select(.target.name=="mpv_playback" and .executable!=null) | .executable' /tmp/kinora-player.json)
python3 scripts/test-screen-transfer.py target/debug/kinora-server "$player" "$LAN_IP"
python3 scripts/test-owned-cast.py target/debug/kinora-server "$LAN_IP" --queue
```

## Starttid och återhämtning

Samma [720p-prov som för v2.5.0](V2_VALIDATION.sv.md#start-och-återanslutning)
med 20 starter per kombination av 0, 12 och 29 minuter samt pausad och
pågående start. Tabellen visar millisekunder. p95 är det 114:e värdet av
120 sorterade mätningar. Belastningen varierar mellan körningarna.

| Version | Video | Median | p95 | Längsta tid |
|---|---|---:|---:|---:|
| v2.5.0 | Kopierad H.264 | 856 | 1 332 | 2 373 |
| v3.0.0-rc.1 | Kopierad H.264 | 637 | 1 094 | 1 265 |
| v2.5.0 | Omkodad 720p | 1 755 | 2 875 | 3 607 |
| v3.0.0-rc.1 | Omkodad 720p | 1 350 | 2 267 | 3 288 |

Alla 12 grupper klarade 20 av 20 starter med rätt scen och text inom
gränserna på fem respektive tio sekunder. En separat tvåminuterspaus
bestod. Utan server lästes minst 1 800 fragment under en timmes video med
FFmpegs inläsning accelererad 15 gånger. Efter fem sekunders avbrott vid
29 minuter återkom avkodad bild och svensk text på 1,12 sekunder.

## Källor och sparade data

- En lokal torrent med en fildelare och en lokal HTTPS-källa klarade en
  timmes media och ett hopp till 29 minuter. Ett prov med nginx avvisade
  okrypterad RD+-överlämning. När en testlänk inte gick att förnya behöll
  servern tiden 29 minuter och bad om hjälp från telefonen. Inget aktivt
  RD+-konto användes.
- Servern öppnade databaser från v2.5.0 och v2.9.1 och återställde både
  äldre och nya säkerhetskopior. Bibliotek, inloggning och två positioner
  vid 29 minuter bevarades. Den nya kopian innehöll även kön.
- Serverns köprov kontrollerar att första visningen ger räknaren 1.
  Databastestet skickar ett andra slutmeddelande för samma uppspelning
  och kontrollerar att först en ny visning höjer räknaren till 2.

## Buffring vid kvalitetsbyte

Med [samma korta klipp och nätprofil](V2_VALIDATION.sv.md#v25-server-och-sändare)
som i v2.5.0 gav både sändaren och servern 0,00 sekunders beräknad
buffring efter start i samtliga tre försök. Högsta tillåtna bithastighet
växlade mellan 10 och 2 Mbit/s. Startmedianerna var 1,46 sekunder på
sändaren och 1,76 sekunder på servern. Motsvarande tidigare värden var
0,95 och 0,75 sekunder. RC-provet delade CPU med långtestet. Den korta
mätningen inkluderar beräknad överföringstid och ska hållas isär från
tabellen över tid till avkodad bild.

När de korta proven kördes ett i taget utan långtestet blev medianen
1,03 sekunder på sändaren och 1,60 sekunder på servern. Båda hade fortsatt
0 sekunders beräknad buffring. I detta prov var uppstarten på servern
långsammare än vid de tidigare mätningarna på v2.5.0.

I det separata serverprovet `server_episode` tog ett anrop till FFmpeg
längre än tidsgränsen på 20 sekunder mellan segment 200 och 300 vid
första försöket. Andra tester pågick samtidigt. Orsaken är inte fastställd.
Vid omkörningen med oförändrad tidsgräns levererade servern alla 900 segment
på den timslånga tidslinjen. Den växlade kvalitet 12 gånger och klarade
ett simulerat avbrott på fem sekunder vid 29 minuter med 0,00 sekunders
beräknad buffring. Beräkningen använder en buffert på högst 24 sekunder.

## Uppgradering från v2.9.1

Provkörningarna börjar med de publicerade installationsfilerna för v2.9.1.
[Kontrollsummorna](../scripts/previous-package.sh) är låsta i testet.
På Android signeras båda testkopiorna med samma tillfälliga nyckel. Det
provar Androids uppgradering med bevarade data. Den publicerade APK-filens
signatur kontrolleras separat vid utgivningen.

| Plattform | Vad kontrolleras efter uppgradering och återställning? |
|---|---|
| Windows x64 | Bibliotek, köplats 7 och sparad tid från spelaren. Ändringen till köplats 42 försvinner efter återställning. |
| Debian amd64 | Sparad tid vid 29 minuter, bibliotek, kö och databasens integritet. En ny filmuppspelning ska slutföras vid varje start. |
| Flatpak på Wayland | Samma datakontroller som för Debian samt fönster och uppspelning i Weston. |
| Android TV och telefon | Samma kontroller som för Windows via den installerade appen och dess spelare. |

Alla fem plattformarna klarade dessa kontroller i
[GitHub Actions](https://github.com/felixarvid2/Kinora/actions/runs/52600324308).
I en tidigare körning slutade telefonemulatorns webbvy att svara på
testkommandon efter omstart. [Pixel 6-provet](https://github.com/felixarvid2/Kinora/actions/runs/52600324308/job/162772535715)
klarade därefter återställningen och alla sex skärmbyten i följd.
Telefonens process var avslutad vid varje avbrott. Den lokala körningen med
API-klient i stället för telefon klarade också alla sex skärmbyten.

## Uppföljning inför v3.0.0

Vid omtestet av RC1 klarade [Android](https://github.com/felixarvid2/Kinora/actions/runs/52614029570)
alla sex skärmbyten. [Windows](https://github.com/felixarvid2/Kinora/actions/runs/52614104815)
klarade uppgradering och återställning. Serverprovet klarade alla 900 segment
utan beräknat spelstopp. Vid 42:08 gick det dock 19,14 sekunder mellan
starten av ett FFmpeg-anrop för undertexter och nästa videoanrop.
Fördröjningen återkom inte vid tolv isolerade omprov. Orsaken är okänd.

I v3.0.0 ska OK på Android TV aktivera den synliga knappen för att hoppa
över intro eller eftertexter. Prova med både synliga och dolda spelkontroller.
Kontrollera att uppspelningen fortsätter även om du håller kvar knappen
och att du kan pausa med ett nytt tryck när hoppknappen har försvunnit.

Beslutet för v3.0.0 är att släppa den stabila versionen efter de automatiska
kontrollerna. Testgruppens egna prov, inklusive fysisk tv och ett aktivt
Real-Debrid-konto, följs upp efter utgivningen.
