# Kinora 4.1.6 · Hitta något att se med fjärrkontrollen

[Användarguide](USER_GUIDE.sv.md#hitta-något-att-se) · [Grundfunktioner och reseläge](V4_1_5_VALIDATION.sv.md)

Den här utgåvan slutför etapp 4.7. Kortet öppnar en gemensam vy med
handling och omslag när de finns. Filtrens bekräftade träffar visas före
osäkra alternativ. För en osäker version visas vilka uppgifter som saknas.
På tv står fokus på det första alternativet. Ett fördröjt svar från en
server får inte ändra valet medan vyn är öppen.

## Testa med fjärrkontrollen

1. Använd två versioner av samma avsnitt. Den ena ska ha svenskt tal
   och den andra engelskt tal med svensk text. Lägg gärna till en tredje
   version utan språkmetadata.
2. Öppna **Hitta något att se**. Flytta förbi sökrutan och kontrollera att
   tangentbordet förblir stängt tills du väljer rutan med OK.
3. Välj **Svenskt tal**, spara filtret och öppna avsnittet. Kontrollera
   att versionen med svenskt tal har fokus och att den med enbart svensk
   text är bortfiltrerad. En osäker träff ska vara märkt.
4. Starta uppspelningen med OK. Dölj reglagen med Tillbaka, spola med
   högerpil och kontrollera att tiden ändras. En bild kan visas när
   miniatyrbilder är aktiverade och källan kan avkodas.
5. Tryck Tillbaka med dolda reglage. Kontrollera att samma kort har fokus
   på samma plats och att filtret fortfarande är valt. Om du börjar bläddra
   innan alla svar kommit ska fokus stanna där du har flyttat det.

## Automatiska tester

Kör från projektroten med projektets beroenden installerade.

```sh
npm test -- src/tv.test.tsx src/pages/Discover.test.tsx src/services/discover.test.ts src/components/SeekBar.test.tsx --maxWorkers=2
```

Testet i `src/tv.test.tsx` använder appens router och en simulerad tv,
mediespelare och fjärrkontroll. Det fångar bland annat dubbla poster för
spelaren i Androids navigeringshistorik. De separata testerna kontrollerar
språk, spår, versioner, exakt rulläge och förhandsbildens livscykel.
