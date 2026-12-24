/* Google Analytics for this website only. The Apiferry app and server have no analytics.
   - Visitors in the EEA, the UK and Switzerland: no analytics cookies (consent stays denied).
   - No ads and no ad personalisation anywhere.
   - Only the page's path and any utm_ campaign tags are sent, not the rest of the address.
   - Off on localhost, and when the browser asks not to be tracked. */
(() => {
  const host = location.hostname;
  if (host !== "saikatnjm.github.io") return;
  if (navigator.globalPrivacyControl || navigator.doNotTrack === "1") return;
  const ID = "G-WN21CZB676";
  const off = { ad_storage: "denied", ad_user_data: "denied", ad_personalization: "denied" };
  const EU = "AT BE BG HR CY CZ DK EE FI FR DE GR HU IE IT LV LT LU MT NL PL PT RO SK SI ES SE IS LI NO GB CH".split(" ");
  const utm = [...new URLSearchParams(location.search)].filter(([k]) => k.startsWith("utm_"));
  const query = utm.length ? "?" + new URLSearchParams(utm) : "";
  window.dataLayer = window.dataLayer || [];
  function gtag() { window.dataLayer.push(arguments); }
  gtag("consent", "default", { ...off, analytics_storage: "granted" });
  gtag("consent", "default", { ...off, analytics_storage: "denied", region: EU });
  gtag("js", new Date());
  gtag("config", ID, {
    page_location: location.origin + location.pathname + query,
    allow_google_signals: false,
    allow_ad_personalization_signals: false,
  });
  const s = document.createElement("script");
  s.async = true;
  s.src = "https://www.googletagmanager.com/gtag/js?id=" + ID;
  document.head.appendChild(s);
})();
