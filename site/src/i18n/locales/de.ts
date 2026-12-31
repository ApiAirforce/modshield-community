import type { Copy } from "./en";

// German. Mirrors en.ts exactly; only values are translated. Code/product tokens
// (curl, mb_…, emoji) stay as-is.
const copy: Copy = {
  workflow: {
    skip: "Zum Inhalt", learnMore: "Mehr erfahren",
    kicker: "So greift der Linkfilter", caption: "Beispiel für eine unerlaubte Einladung auf Discord.",
    stages: {
      message: { label: "Nachricht", channel: "#allgemein", author: "Neues Mitglied", text: "Kommt auf meinen Server", link: "discord.gg/…" },
      checks: { label: "Prüfung", items: [
        { k: "Einladung", v: "Anderer Server", bad: true },
        { k: "Freigabe", v: "Nicht auf der Liste", bad: true },
        { k: "Ausnahme", v: "Keine" }
      ] },
      action: { label: "Aktion", items: ["Nachricht gelöscht", "Verstoß erfasst", "Mitglied informiert"] },
      record: { label: "Protokoll", fields: [
        { k: "Regel", v: "Links und Einladungen" }, { k: "Aktion", v: "Löschen und verwarnen" },
        { k: "Durch", v: "ModShield" }, { k: "Eintrag", v: "Fall und Protokoll" }
      ] }
    },
    next: "Bei weiteren Verstößen gelten die von dir festgelegten Maßnahmen.",
    previewLabel: "Beispielansicht des ModShield-Dashboards",
    previewNote: "Beispiel mit fiktiven Daten."
  },
  nav: {
    features: "Funktionen",
    how: "So funktioniert's",
    platform: "Plattform",
    pricing: "Preise",
    api: "API",
    docs: "Docs",
    faq: "FAQ",
    openDashboard: "Dashboard öffnen",
  },
  hero: {
    eyebrow: "Discord + Telegram",
    title1: "Weniger Spam.",
    title2: "Mehr Zeit für deine Community.",
    sub: "Filtere Einladungen, stoppe Raids und schränke verdächtige Konten ein. Lege für jeden Server eigene Regeln fest und prüfe alle Aktionen im Dashboard.",
    ctaPrimary: "Dashboard öffnen",
    ctaSecondary: "So funktioniert's ↓",
    ctaInvite: "Zu Discord hinzufügen",
    note: "Keine Kreditkarte. Anmeldung mit Discord, Telegram oder E-Mail-Adresse.",
  },
  features: {
    heading: "Alles, womit eine Community wirklich angegriffen wird",
    sub: "Acht Schutzmechanismen, pro Server justiert — kein Einstellungs-Labyrinth.",
    items: [
      { icon: "🔗", title: "Link- & Invite-Filter", body: "Killt Werbung im Moment, in dem sie landet. Löst unbekannte Discord-Invites (und Vanity-Links) zum echten Server auf, führt eine Allowlist pro Server und eskaliert Wiederholungstäter mit verfallenden Strikes." },
      { icon: "🌊", title: "Flood- & Raid-Filter", body: "Erkennt Burst-Spam, kanalübergreifenden Spam und inhaltsgleichen Spam in einem gleitenden Fenster und entfernt den ganzen Burst in einem einzigen Bulk-Delete statt in hundert Einzelaufrufen." },
      { icon: "🧹", title: "Content-Automod", body: "Blocklisten (Teilwort, ganzes Wort oder Regex), Caps, Mention-Spam, Emoji-Spam, Zalgo und Duplikat-Flooding — mit Ausnahmen, und Regexes einmal kompiliert, damit ein pathologisches Muster den Bot nicht ausbremst." },
      { icon: "🔒", title: "Ausbruchsicheres Jail", body: "Sichert die Rollen des Mitglieds, entzieht sie und wendet das Jail erneut an, wenn es geht und wiederkommt. Befristet oder unbefristet. Auf Telegram treiben dieselben Regeln eine Supergruppen-Einschränkung." },
      { icon: "🚨", title: "Raid-Schutz", body: "Ein Join-Gate nach Account-Alter und Avatar, plus ein Join-Velocity-Lockdown, der einrastet und jede Ankunft prüft, bis du ihn aufhebst." },
      { icon: "🧨", title: "Anti-Nuke", body: "Überwacht das Audit-Log auf einen Admin, der massenhaft Kanäle löscht oder bannt, entzieht dessen Rollen und alarmiert dich. Owner und vertraute Admins sind ausgenommen — und es scheitert sicher, nie auf Verdacht." },
      { icon: "🤖", title: "KI-Moderation", body: "Kontextbewusste Moderation, die liest, was eine Regel nicht kann: Sarkasmus, verschleierte Belästigung, ein als freundliche DM getarnter Scam. Modell und Richtlinie pro Server." },
      { icon: "📋", title: "Mod-Log & Fälle", body: "Jede Aktion wird ein nummerierter Fall mit Mod-Log-Eintrag. Verwarnungen eskalieren automatisch zu Timeout, Jail oder Bann nach der Richtlinie, die du festlegst." },
    ],
  },
  how: {
    heading: "In Minuten live",
    sub: "Drei Schritte. Kein Server, keine Datenbank, kein Deployment.",
    steps: [
      { title: "Bot hinzufügen", body: "Lade ihn auf deinen Discord-Server ein oder füge ihn deiner Telegram-Gruppe als Admin hinzu. Das ist der einzige Einrichtungsschritt." },
      { title: "Dashboard öffnen", body: "Melde dich mit Discord, Telegram oder einer E-Mail-Adresse an. Jeder Server, den du verwaltest, taucht auf — beide Plattformen, eine Liste." },
      { title: "Einmal justieren", body: "Schalte die gewünschten Filter ein und setze die Schwellenwerte. Nichts zu deployen, nichts neu zu starten — Änderungen wirken sofort." },
    ],
  },
  dashboard: {
    heading: "Ein Dashboard. Dein ganzes Team.",
    lead: "Fasse deine Server zu einem Team zusammen und gib deinen Moderatoren genau den Zugriff, den sie haben sollen — ohne jemandem die Schlüssel zu übergeben.",
    bullets: [
      { b: "Rollen, die etwas bedeuten:", t: "Owner führt das Team, Admin bearbeitet Einstellungen, Viewer ist wirklich nur lesend." },
      { b: "Einladung per Link oder E-Mail", t: "— einmalig, ablaufend, auf Wunsch an eine Adresse gebunden." },
      { b: "Plattform-Admins werden nie ausgesperrt", t: "— das Gruppieren eines Servers beschlagnahmt ihn nicht." },
      { b: "Discord und Telegram nebeneinander", t: "in derselben Server-Auswahl." },
    ],
  },
  ai: {
    heading: "Der Filter, der zwischen den Zeilen liest.",
    lead: "Stichwortlisten fangen den Spam von gestern. KI-Moderation beurteilt die Nachricht im Kontext — anhand einer Richtlinie, die du schreibst, pro Server.",
    bullets: [
      { b: "Deine Regeln, deine Worte", t: "— die Richtlinie ist ein Prompt in Klartext, den du steuerst." },
      { b: "Konservativ ausgelegt", t: "— Grenzfälle oder harmlose Nachrichten bleiben unangetastet." },
      { b: "Scheitert offen", t: "— ist das Modell langsam oder down, geht die Nachricht durch. Es bestraft nie auf Verdacht." },
      { b: "Begrenzt", t: "— ein hartes Tageslimit pro Server, plus Vorfilter, damit triviale Nachrichten es nie erreichen." },
    ],
    verdictScamText: "„schreib mir für ein gratis Nitro-Geschenk 🎁 Link in Bio“",
  },
  platform: {
    heading: "Nicht nur ein Bot — eine Plattform",
    sub: "Steuere ihn aus deinen eigenen Systemen oder baue dein Produkt darauf auf.",
    cards: [
      { icon: "🔌", title: "Eine echte REST-API", body: "Erzeuge im Dashboard einen scoped Key und lies dein Mod-Log, liste deine Server oder schiebe eine Config-Änderung aus deinem eigenen Code — dieselben Aktionen wie das Dashboard, über HTTP. Nur-Lesen oder Lesen-Schreiben, mit einem Klick widerrufbar." },
      { icon: "🧩", title: "Deine Daten, im Dashboard", body: "Zeige die eigenen Daten deines Produkts — Support-Tickets, Abrechnung, alles — direkt im Operator-Panel. Der Bot holt sie serverseitig von einem Endpoint, den du benennst, oder bettet deine Seite ein. Kein Secret erreicht je den Browser." },
      { icon: "⚙️", title: "Bring dein eigenes Backend mit", body: "Richte die Moderations-Engine auf dein eigenes Modell oder Konto-System. Der KI-Klassifikator, die /link- und /balance-Skills — alles sitzt hinter einem sauberen Vertrag, sodass der Bot produktneutral bleibt und deine Logik andockt. Enterprise / White-Label." },
    ],
    ctaDocs: "API-Doku lesen",
    ctaKey: "Key erstellen",
    enterpriseNote: "Enterprise / White-Label.",
  },
  pricing: {
    heading: "Einfache Preise",
    sub: "Starte kostenlos. Upgrade, wenn du mehr Spielraum willst — weniger als ein Kaffee im Monat.",
    free: {
      name: "Free",
      price: "$0",
      period: "für immer",
      blurb: "Alles, was du brauchst, um Discord und Telegram zu moderieren. Keine Karte nötig.",
      features: [
        "Link-, Flood-, Raid- & Content-Automod",
        "Jail, Anti-Nuke, Mod-Log & Fälle",
        "Web-Dashboard + Teams",
        "Discord und Telegram, ein Konto",
        "Community-Features (Leveling, Tickets, Giveaways, …)",
      ],
      cta: "Dashboard öffnen",
    },
    premium: {
      name: "Premium",
      price: "$2.99",
      period: "/ Monat",
      altPrice: "$29.99",
      altPeriod: "/ Jahr",
      altNote: "Bester Preis · ca. $2.50 / Monat",
      blurb: "Für Communities mit mehr KI-Budget, höheren Limits und Priority-Support.",
      features: [
        "Alles aus Free",
        "Höheres KI-Moderations-Budget",
        "Höhere Rate- & Speicher-Limits",
        "Priority-Support",
        "Früher Zugang zu neuen Premium-Features",
      ],
      cta: "Demnächst",
      badge: "Jahresabo lohnt sich",
      featured: true,
      priceNote: "oder $29.99 jährlich",
    },
    note: "Checkout ist noch nicht live — der Bot ist heute kostenlos nutzbar. Premium-Preise stehen fest: $2.99/Monat oder $29.99/Jahr, sobald Billing startet.",
  },
  trust: {
    heading: "Gebaut, um dir keinen Ärger zu machen",
    sub: "Ein Moderations-Bot, der danebenhaut, ist schlimmer als keiner. Dieser ist darum herum konstruiert.",
    cards: [
      { icon: "🕊️", title: "Fehler laufen in die sichere Richtung", body: "Jeder unsichere Pfad scheitert harmlos: eine langsame KI lässt die Nachricht durch, und ein nicht verifizierbarer Admin-Check unternimmt lieber gar nichts, als einem echten Admin die Rollen zu entziehen." },
      { icon: "↩️", title: "Umkehrbar per Design", body: "Das Jail sichert die Rollen eines Mitglieds und gibt sie bei der Freilassung zurück. Strikes verfallen. Nichts, was der Bot tut, ist eine Einbahnstraße." },
      { icon: "🔎", title: "Alles ist aktenkundig", body: "Nummerierte Fälle und ein Mod-Log-Eintrag für jede Aktion — wer, was, warum, wann. Keine stillen Löschungen, von denen du erst durch ein verärgertes Mitglied erfährst." },
    ],
  },
  faq: {
    heading: "Fragen",
    items: [
      { q: "Läuft er wirklich auf Discord und Telegram?", a: "Ja — und nicht als zwei zusammengeschraubte Bots. Die Moderations-Engine ist plattformunabhängig; Discord und Telegram sind zwei Eingänge zu denselben Regeln, denselben Einstellungen und derselben Historie. Ein Filter, den du einmal justierst, verhält sich auf beiden gleich." },
      { q: "Wie lange dauert die Einrichtung?", a: "Minuten. Bot einladen, Dashboard öffnen, die gewünschten Filter einschalten. Nichts zu installieren, kein Server zu mieten und keine Datenbank zu betreiben — wir hosten alles." },
      { q: "Was kostet es?", a: "Die grundlegende Moderation ist kostenlos. Sobald der Checkout verfügbar ist, kostet Premium 2,99 USD pro Monat oder 29,99 USD pro Jahr." },
      { q: "Markiert die KI-Moderation meine normalen Mitglieder?", a: "Sie ist bewusst konservativ: Grenzfälle und harmlose Nachrichten bleiben unangetastet, und du schreibst die Richtlinie, gegen die sie urteilt, pro Server. Ist das Modell langsam oder nicht erreichbar, scheitert der Bot offen — er lässt die Nachricht zu, statt jemanden auf Verdacht zu bestrafen." },
      { q: "Können meine Moderatoren helfen, ohne dass ich die Schlüssel übergebe?", a: "Genau dafür sind Teams da. Lade sie mit einer Rolle ein: Admins können Einstellungen ändern, Viewer nur schauen. Eigentum wird ausdrücklich übertragen, und die eigenen Plattform-Admins eines Servers werden nie ausgesperrt." },
      { q: "Was, wenn der Bot etwas falsch macht?", a: "Jede Aktion ist ein nummerierter Fall im Mod-Log, du siehst also genau, was passiert ist und warum. Jails stellen die ursprünglichen Rollen des Mitglieds wieder her, wenn du sie aufhebst, und Strikes verfallen mit der Zeit, statt jemandem ewig zu folgen." },
    ],
  },
  closer: {
    heading: "Setz ihn auf deinem Server ein.",
    sub: "Anmelden, Bot hinzufügen, einschalten, was du brauchst. Dauert Minuten.",
    cta: "Dashboard öffnen",
  },
  footer: {
    features: "Funktionen",
    pricing: "Preise",
    terms: "AGB",
    privacy: "Datenschutz",
    contact: "Kontakt",
    dashboard: "Dashboard",
  },
};

export default copy;
