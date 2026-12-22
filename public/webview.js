// Android draws Kinora with the phone's "Android System WebView", which the
// Play Store keeps up to date. One that is too old shows nothing at all, so
// this says why. Written for such old ones: no modern JavaScript here.
(function () {
  var found = /Android.* Chrome\/(\d+)/.exec(navigator.userAgent);
  if (!found || Number(found[1]) >= 111) return;
  var swedish = /^sv/.test(navigator.language);
  var box = document.createElement("div");
  box.id = "old-webview";
  box.setAttribute("style", "position:fixed;top:0;right:0;bottom:0;left:0;padding:25vh 32px 0;background:#0b0d12;color:#eceef4;font:17px/1.5 sans-serif;text-align:center");
  box.textContent = swedish
    ? "Kinora behöver en nyare version av Android System WebView (111 eller senare, den här är " + found[1] + "). Uppdatera den i Play Butik och öppna Kinora igen."
    : "Kinora needs a newer Android System WebView (111 or later, this is " + found[1] + "). Update it in the Play Store, then open Kinora again.";
  document.body.appendChild(box);
})();
