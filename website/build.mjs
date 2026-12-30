// Run from the repository root with Node 20+. The optional JSON is from GET /releases.
import { cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';

const repo = 'https://github.com/felixarvid2/Kinora';
const releases = process.argv[2] ? JSON.parse(readFileSync(process.argv[2], 'utf8')) : [];
// /releases/latest omits prereleases, which include Kinora's Android and desktop packages.
const release = releases.find(r => !r.draft && /^v\d+\.\d+\.\d+$/.test(r.tag_name) && r.assets.length);
const tag = release?.tag_name;
const notes = tag ? repo + '/releases/tag/' + tag : repo + '/releases';
const out = 'website/dist';
mkdirSync(out, { recursive: true });
cpSync('website/assets', out + '/assets', { recursive: true });
cpSync('docs/images', out + '/images', { recursive: true });
cpSync('public/kinora.svg', out + '/kinora.svg');
// Separate document with no dependency on the marketing site or a build tool.
mkdirSync(out + '/cast', { recursive: true });
for (const name of ['index.html', 'receiver.js', 'receiver.css', 'kinora.svg']) {
  cpSync('cast-receiver/' + name, out + '/cast/' + name);
}

const icon = name => `<svg class="icon ${name}" aria-hidden="true"><use href="assets/icons.svg#${name}"/></svg>`;
const brand = `<a class="brand" href="#home"><svg aria-hidden="true" viewBox="0 0 46 46">
  <defs><linearGradient id="warm" x2="1" y2="1"><stop stop-color="#ffb347"/><stop offset="1" stop-color="#ff5e62"/></linearGradient></defs>
  <circle cx="23" cy="23" r="20" fill="none" stroke="url(#warm)" stroke-width="5"/>
  <path d="M18 13.5v19l15-9.5z" fill="url(#warm)"/></svg>Kinora</a>`;

function page(lang) {
  const t = (sv, en) => lang === 'sv' ? sv : en;
  const guide = repo + '/blob/HEAD/docs/' + t('USER_GUIDE.sv.md', 'USER_GUIDE.md');
  const description = t(
    'Samla filmer, serier och musik på ett ställe. Spela upp på datorn, mobilen och tv:n utan konto eller abonnemang.',
    'Bring your movies, shows and music together. Play them on your computer, phone and TV without an account or subscription.'
  );
  const nav = [
    ['home', t('Översikt', 'Overview')],
    ['features', t('Funktioner', 'Features')],
    ['download', t('Ladda ner', 'Download')],
    ['faq', t('Vanliga frågor', 'FAQ')]
  ];
  const features = [
    ['library', t('Ett bibliotek', 'One library'), t('Gör dina mappar till ett sökbart bibliotek med omslag och spellistor.', 'Turn your folders into a searchable library with cover art and playlists.')],
    ['play', t('Spela nästan allt', 'Play almost anything'), t('Byt ljudspår, välj undertexter och fortsätt där du slutade.', 'Switch audio tracks and subtitles. Pick up where you left off with mpv.')],
    ['shield', t('Lokalt och privat', 'Local and private'), t('Biblioteket sparas på din enhet. Du kan spela lokala filer helt offline.', 'Your library stays on your device. Play local files completely offline.')],
    ['devices', t('Flera skärmar', 'Multiple screens'), t('Strömma från din egen server till datorn, mobilen eller tv:n på hemnätverket.', 'Stream from your own server to a computer, phone or TV on your home network.')]
  ];
  const shots = [
    ['home', t('Startsida', 'Home'), t('Fortsätt titta och se vilka filmer du nyss lagt till.', 'Continue watching and see the movies you recently added.')],
    ['movies', t('Filmbibliotek', 'Movie library'), t('Sök bland dina filmer eller filtrera på genre, favoriter och osedda titlar.', 'Search your movies or filter by genre, favourites and unwatched titles.')],
    ['film', t('Filmdetaljer', 'Movie details'), t('Läs om handlingen, se vilka som medverkar och välj vad du vill spela.', 'Read the synopsis, check the cast and choose what to play.')]
  ];
  const platforms = [
    ['windows', 'Windows', '64-bit · EXE', 'x64-setup.exe', t('Installationsprogrammet har testats automatiskt och saknar digital signatur. Windows kan visa en varning.', 'The installer is tested in CI and is unsigned. Windows may show a warning.')],
    ['linux', 'Linux', 'Ubuntu 24.04 · AMD64 · DEB', 'amd64.deb', t('Linux är den mest testade plattformen. Installera paketet med apt.', 'Linux is the most thoroughly tested platform. Install the package with apt.')],
    ['android', 'Android', 'Android 8+ · ARM64 · APK', 'android-arm64.apk', t('För mobiler, surfplattor och nyare tv-apparater. Testad i emulator.', 'For phones, tablets and newer TVs. Tested on emulators.')],
    ['tv', 'Android TV', 'Android 8+ · ARM32 · APK', 'android-arm32.apk', t('För tv-apparater och boxar som kräver 32-bitarsversionen. Testad i emulator.', 'For TVs and boxes that require the 32-bit version. Tested on emulators.')],
    ['server', t('Linuxserver', 'Linux server'), 'x86-64 · DEB', 'amd64.deb', t('Medieserver med valfri systemd-tjänst. Kräver ingen skrivbordsmiljö.', 'Headless media server with an optional systemd service.')],
    ['server', 'Raspberry Pi', 'Linux · ARM64', 'linux-arm64', t('Enbart medieservern. Testad under emulering.', 'Media server only. Tested under emulation.')]
  ];
  const questions = [
    [t('Är Kinora gratis?', 'Is Kinora free?'), t('Ja. Kinora är fri programvara med öppen källkod under GPL 3.0 eller senare. Du behöver inget abonnemang.', 'Yes. Kinora is free and open source under GPL 3.0 or later. No subscription is required.')],
    [t('Behöver jag ett konto eller internet?', 'Do I need an account or internet access?'), t('Du kan spela egna filer utan konto och internet. För att hämta filmuppgifter från TMDB behöver du internet och en egen kostnadsfri API-nyckel. Om du ansluter till en Kinora-server loggar du in på den servern.', 'Local playback works offline without an account. Fetching movie details from TMDB needs internet access and your own free API key. Connecting to a Kinora server requires an account on that server.')],
    [t('Hur lägger jag till mina filmer och min musik?', 'How do I add my movies and music?'), t('Öppna inställningarna, välj Bibliotek och lägg till en mapp. Välj vilken typ av innehåll mappen har så skannar Kinora filerna. Du kan också öppna en enskild fil direkt.', 'Go to Settings, choose Libraries and add a folder. Select the type of media it contains so Kinora can scan the files. You can also open a single file directly.')],
    [t('Kan jag spela upp från en nätverksdisk?', 'Can I play files from network storage?'), t('Ja. Under Nätverk kan du lägga till en källa via SMB, WebDAV eller DLNA. Du kan bläddra bland filerna direkt eller lägga till dem i biblioteket.', 'Yes. In Network, add an SMB, WebDAV or DLNA source. Browse the files directly or add them to your library.')],
    [t('Finns Kinora för macOS?', 'Is Kinora available for macOS?'), t('Det finns inget färdigt installationspaket för macOS ännu. Källkoden och bygginstruktionerna finns på GitHub, men själva appen är ännu inte testad på Mac.', 'There is no macOS installer yet. Source code and build instructions are on GitHub, but the app has yet to be tested on a Mac.')]
  ];
  function packageLink([id, name, spec, suffix, details]) {
    const prefix = id === 'server' ? 'kinora-server' : 'Kinora';
    // Server packages can ship separately. Match each architecture to
    // its own published release without changing the app download URLs.
    const filename = r => `${prefix}_${r.tag_name.replace(/^(?:server-)?v/, '')}_${suffix}`;
    const source = id === 'server' ? releases.find(r => !r.draft && !r.prerelease
      && /^(?:server-)?v\d+\.\d+\.\d+$/.test(r.tag_name)
      && r.assets.some(a => a.name === filename(r))) : release;
    const file = source?.assets.find(a => a.name === filename(source));
    const url = file ? repo + '/releases/download/' + source.tag_name + '/' + file.name : repo + '/releases';
    return `<div class="platform">
      ${icon(id)}<div><h3>${name}</h3><span>${spec}</span></div>
      <p>${details}${id === 'server' ? ` <a href="${repo}/blob/${source?.tag_name ?? 'HEAD'}/docs/${suffix === 'linux-arm64' ? 'RASPBERRY_PI' : 'LINUX_SERVER'}.md">Guide&nbsp;${icon('external')}</a>` : ''}</p>
      <a class="button" href="${url}" aria-label="${file ? t('Ladda ner', 'Download') : 'GitHub Releases'} · ${name} ${spec}">
        ${file ? icon('download') + t('Ladda ner', 'Download') : 'GitHub ' + icon('external')}
      </a></div>`;
  }

  return `<!doctype html>
<html lang="${lang}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Kinora – ${t('Ditt mediecenter. På dina villkor.', 'Your media centre. On your terms.')}</title>
  <meta name="description" content="${description}">
  <meta name="theme-color" content="#09090b">
  <meta property="og:image" content="https://felixarvid2.github.io/Kinora/assets/orbit.webp">
  <link rel="icon" href="kinora.svg">
  <link rel="alternate" hreflang="sv" href="index.html">
  <link rel="alternate" hreflang="en" href="en.html">
  <link rel="preload" href="assets/inter.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="stylesheet" href="assets/style.css">
  <script defer src="assets/site.js"></script>
</head>
<body>
  <header>
    <div class="wrap bar">
      ${brand}
      <nav id="navigation">${nav.map(([id, title]) => `<a href="#${id}">${title}</a>`).join('')}</nav>
      <div class="tools">
        <details class="language">
          <summary aria-label="${t('Byt språk', 'Change language')}">${icon('globe')}${lang.toUpperCase()}${icon('next')}</summary>
          <div><a lang="sv" href="index.html">Svenska</a><a lang="en" href="en.html">English</a></div>
        </details>
        <a class="button github-link" aria-label="GitHub" href="${repo}">${icon('github')}<span>GitHub</span>${icon('external')}</a>
        <button id="menu" aria-controls="navigation" aria-expanded="false" aria-label="${t('Meny','Menu')}">${icon('menu')}${icon('close')}</button>
      </div>
    </div>
  </header>
  <main>
    <section class="hero" id="home">
      <div class="scenes" aria-hidden="true">
        <img class="current" src="assets/orbit.webp" fetchpriority="high" alt="">
        <img src="assets/harbour.webp" fetchpriority="low" alt="">
        <img src="assets/forest.webp" fetchpriority="low" alt="">
      </div>
      <div class="wrap hero-inner">
        <div class="intro">
          <a class="release" href="${notes}"><i></i>${tag ? 'Kinora ' + tag : t('Öppen källkod', 'Open source')}<span></span>${t('Se nyheter','Release notes')}${icon('next')}</a>
          <h1>${t('Ditt mediecenter.', 'Your media centre.')}<br><em>${t('På dina villkor.', 'On your terms.')}</em></h1>
          <p>${description}</p>
          <div class="actions">
            <a class="button primary" href="#download">${icon('download')}${t('Ladda ner Kinora', 'Download Kinora')}</a>
            <a class="button" href="#screenshots">${icon('photo')}${t('Se skärmbilder', 'View screenshots')}</a>
          </div>
          <div class="systems">${platforms.slice(0,4).map(([id,name])=>`<a href="#download">${icon(id)}${name}</a>`).join('')}</div>
        </div>
        <div class="controls" role="group" aria-label="${t('Bakgrundsbild', 'Background image')}">
          <div class="dots">${[t('Rymden','Space'),t('Fyren','Lighthouse'),t('Slottet','Castle')].map((label,i)=>`<button aria-label="${label}" aria-pressed="${i===0}"></button>`).join('')}</div>
          <button class="prev" aria-label="${t('Föregående bild','Previous image')}">${icon('next')}</button>
          <button class="forward" aria-label="${t('Nästa bild','Next image')}">${icon('next')}</button>
        </div>
      </div>
    </section>
    <section id="features" aria-label="${nav[1][1]}">
      <div class="wrap features">${features.map(([id,title,copy])=>`<div>${icon(id)}<h2>${title}</h2><p>${copy}</p></div>`).join('')}</div>
    </section>
    <section id="screenshots" class="wrap section gallery">
      <div>
        <h2>${t('En titt i Kinora', 'Inside Kinora')}</h2>
        <p>${t('Skärmbilder från appens exempelbibliotek.', 'Screenshots from the sample library.')}</p>
        <div class="choices">${shots.map(([, title,copy],i)=>`<button aria-pressed="${i===0}"><strong>${title}</strong><span>${copy}</span></button>`).join('')}</div>
      </div>
      <button class="screen" aria-label="${t('Förstora skärmbilden','Enlarge screenshot')}">
        ${shots.map(([id,title],i)=>`<img ${i ? 'hidden' : ''} loading="lazy" src="images/${id}.webp" width="2560" height="1600" alt="Kinora – ${title}">`).join('')}
        ${icon('expand')}
      </button>
      <dialog aria-label="${t('Skärmbild','Screenshot')}"><button aria-label="${t('Stäng','Close')}">${icon('close')}</button></dialog>
    </section>
    <section id="download" class="section">
      <div class="wrap">
        <h2>${t('Ladda ner Kinora', 'Download Kinora')}</h2>
        <p>${t('Kinora är under utveckling. Uppdateringar installeras manuellt.', 'Kinora is in early development. Updates are installed manually.')} <a href="${notes}">${t('Versionsinformation', 'Release notes')} ${tag || ''}&nbsp;${icon('external')}</a></p>
        <div class="downloads">${platforms.map(packageLink).join('')}</div>
        <a href="${repo}/releases">${t('Alla versioner och kontrollsummor','All releases and checksums')}&nbsp;${icon('external')}</a>
      </div>
    </section>
    <section id="faq" class="wrap section faq">
      <div><h2>${t('Vanliga frågor', 'FAQ')}</h2><a href="${guide}">${t('Läs användarguiden', 'Read the user guide')}&nbsp;${icon('external')}</a></div>
      <div>${questions.map(([q,a])=>`<details><summary>${q}${icon('next')}</summary><p>${a}</p></details>`).join('')}</div>
    </section>
  </main>
  <footer><div class="wrap">${brand}<a href="${repo}">GitHub</a><a href="${repo}/issues">${t('Rapportera fel','Report an issue')}</a><a href="${repo}/blob/HEAD/LICENSE">GPL-3.0+</a></div></footer>
</body>
</html>`;
}

writeFileSync(out + '/index.html', page('sv'));
writeFileSync(out + '/en.html', page('en'));
