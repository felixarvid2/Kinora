const menu = document.querySelector('#menu');
const nav = document.querySelector('nav');
const language = document.querySelector('.language');

function showMenu(open) {
  menu.setAttribute('aria-expanded', open);
  nav.classList.toggle('open', open);
}

menu.addEventListener('click', () => showMenu(!nav.classList.contains('open')));
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) showMenu(false);
  if (!language.contains(event.target)) language.open = false;
});
document.addEventListener('keydown', event => {
  if (event.key !== 'Escape') return;
  if (language.open) {
    language.open = false;
    language.querySelector('summary').focus();
  }
  if (nav.classList.contains('open')) {
    showMenu(false);
    menu.focus();
  }
});
matchMedia('(max-width: 940px)').addEventListener('change', () => showMenu(false));
for (const link of language.querySelectorAll('a')) {
  if (link.lang === document.documentElement.lang) link.setAttribute('aria-current', 'page');
  link.addEventListener('click', () => { link.hash = location.hash; });
}

const links = [...nav.querySelectorAll('a')];
const sections = links.map(a => document.querySelector(a.hash));
function markSection() {
  const end = scrollY + innerHeight >= document.documentElement.scrollHeight - 2;
  const current = end ? links.length - 1 : sections.findLastIndex(section =>
    section.getBoundingClientRect().top <= innerHeight * 0.3 + 30);
  links.forEach((link, index) => {
    if (index === current) link.setAttribute('aria-current', 'location');
    else link.removeAttribute('aria-current');
  });
}
window.addEventListener('scroll', markSection, { passive: true });
window.addEventListener('resize', markSection);
markSection();

const scenes = document.querySelectorAll('.scenes img');
const dots = document.querySelectorAll('.dots button');
let scene = 0;
function selectScene(index) {
  scene = (index + scenes.length) % scenes.length;
  scenes.forEach((img, i) => img.classList.toggle('current', scene === i));
  dots.forEach((dot, i) => dot.setAttribute('aria-pressed', scene === i));
}
dots.forEach((dot, i) => dot.addEventListener('click', () => selectScene(i)));
document.querySelector('.prev').addEventListener('click', () => selectScene(scene - 1));
document.querySelector('.forward').addEventListener('click', () => selectScene(scene + 1));

const choices = document.querySelectorAll('.choices button');
const screen = document.querySelector('.screen');
const shots = screen.querySelectorAll('img');
const dialog = document.querySelector('dialog');
choices.forEach((choice, index) => choice.addEventListener('click', () => {
  choices.forEach((button, i) => button.setAttribute('aria-pressed', i === index));
  shots.forEach((img, i) => { img.hidden = i !== index; });
}));
screen.addEventListener('click', () => {
  dialog.append(screen.querySelector('img:not([hidden])').cloneNode());
  dialog.showModal();
});
dialog.addEventListener('click', () => dialog.close());
dialog.addEventListener('close', () => dialog.querySelector('img').remove());
