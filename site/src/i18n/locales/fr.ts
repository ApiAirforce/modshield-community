import type { Copy } from "./en";

// French. Mirrors en.ts exactly; only values are translated. Code/product tokens
// (curl, mb_…, emoji) stay as-is.
const copy: Copy = {
  nav: {
    features: "Fonctionnalités",
    how: "Comment ça marche",
    platform: "Plateforme",
    pricing: "Tarifs",
    api: "API",
    faq: "FAQ",
    openDashboard: "Ouvrir le dashboard",
  },
  hero: {
    eyebrow: "🛡️ Discord + Telegram · hébergé",
    title1: "Fini le spam, les raids",
    title2: "et l'admin qui pète les plombs.",
    sub: "Un seul moteur de modération, deux portes d'entrée. Filtre de liens, protection contre le flood et les raids, un jail dont on ne s'échappe pas, anti-nuke et modération par IA — pour Discord et Telegram, depuis un seul dashboard. Rien à déployer.",
    ctaPrimary: "Ouvrir le dashboard",
    ctaSecondary: "Voir comment ça marche ↓",
    ctaInvite: "Ajouter à Discord",
    note: "Sans carte bancaire. Connexion avec Discord, Telegram ou une adresse e-mail.",
  },
  features: {
    heading: "Tout ce avec quoi une communauté se fait vraiment attaquer",
    sub: "Huit défenses, réglées serveur par serveur — pas un labyrinthe de paramètres.",
    items: [
      { icon: "🔗", title: "Filtre de liens & d'invitations", body: "Élimine la pub à l'instant où elle tombe. Résout les invitations Discord inconnues (et les liens vanity) vers leur vrai serveur, tient une allowlist par serveur et fait monter la sanction des récidivistes avec des strikes qui expirent." },
      { icon: "🌊", title: "Filtre de flood & de raid", body: "Détecte le spam en rafale, le spam multi-salons et le spam au contenu identique dans une même fenêtre glissante, puis supprime toute la rafale en un seul bulk delete au lieu de cent allers-retours." },
      { icon: "🧹", title: "Automod de contenu", body: "Listes de blocage (sous-chaîne, mot entier ou regex), majuscules, spam de mentions, spam d'emojis, zalgo et flood de doublons — avec des exemptions, et des regex compilées une seule fois pour qu'un motif pathologique ne bloque pas le bot." },
      { icon: "🔒", title: "Jail inviolable", body: "Photographie les rôles du membre, les retire et réapplique le jail s'il part puis revient. Temporaire ou indéfini. Sur Telegram, les mêmes règles pilotent une restriction de supergroupe." },
      { icon: "🚨", title: "Protection anti-raid", body: "Un filtre à l'entrée selon l'ancienneté du compte et l'avatar, plus un verrouillage sur la vitesse d'arrivée qui s'enclenche et filtre chaque nouvel arrivant jusqu'à ce que tu le lèves." },
      { icon: "🧨", title: "Anti-nuke", body: "Surveille le journal d'audit pour repérer un admin qui supprime en masse des salons ou bannit en masse, lui retire ses rôles et t'alerte. L'owner et les admins de confiance sont exemptés — et le système échoue du côté sûr, jamais sur une supposition." },
      { icon: "🤖", title: "Modération par IA", body: "Une modération sensible au contexte qui lit ce qu'une règle ne peut pas : le sarcasme, le harcèlement codé, une arnaque déguisée en DM sympa. Modèle et politique par serveur." },
      { icon: "📋", title: "Mod-log & dossiers", body: "Chaque action devient un dossier numéroté avec une entrée dans le mod-log. Les avertissements montent automatiquement en timeout, jail ou ban selon la politique que tu définis." },
    ],
  },
  how: {
    heading: "En ligne en quelques minutes",
    sub: "Trois étapes. Pas de serveur, pas de base de données, pas de déploiement.",
    steps: [
      { title: "Ajoute le bot", body: "Invite-le sur ton serveur Discord, ou ajoute-le comme admin dans ton groupe Telegram. C'est la seule étape de configuration qui existe." },
      { title: "Ouvre le dashboard", body: "Connecte-toi avec Discord, Telegram ou une adresse e-mail. Chaque serveur que tu administres apparaît — les deux plateformes, une seule liste." },
      { title: "Règle-le une fois", body: "Active les filtres que tu veux et fixe les seuils. Rien à déployer, rien à redémarrer — les changements prennent effet immédiatement." },
    ],
  },
  dashboard: {
    heading: "Un dashboard. Toute ton équipe.",
    lead: "Regroupe tes serveurs en une équipe et donne à tes modérateurs exactement l'accès qu'ils doivent avoir — sans confier les clés à qui que ce soit.",
    bullets: [
      { b: "Des rôles qui veulent dire quelque chose :", t: "l'owner dirige l'équipe, l'admin modifie les réglages, le viewer est réellement en lecture seule." },
      { b: "Invitation par lien ou e-mail", t: "— à usage unique, avec expiration, liée à une adresse si tu le souhaites." },
      { b: "Les admins de la plateforme ne sont jamais mis à la porte", t: "— regrouper un serveur ne s'en empare pas." },
      { b: "Discord et Telegram côte à côte", t: "dans le même sélecteur de serveurs." },
    ],
  },
  ai: {
    heading: "Le filtre qui lit entre les lignes.",
    lead: "Les listes de mots-clés attrapent le spam d'hier. La modération par IA juge le message dans son contexte — selon une politique que tu écris, serveur par serveur.",
    bullets: [
      { b: "Tes règles, tes mots", t: "— la politique est un prompt en langage clair que tu contrôles." },
      { b: "Conservatrice par conception", t: "— les messages limites ou anodins sont laissés tranquilles." },
      { b: "Échoue en mode ouvert", t: "— si le modèle est lent ou hors service, le message passe. Il ne sanctionne jamais sur une supposition." },
      { b: "Bornée", t: "— un plafond quotidien strict par serveur, plus des préfiltres pour que les messages triviaux ne l'atteignent jamais." },
    ],
    verdictScamText: "« écris-moi en DM pour un cadeau Nitro gratuit 🎁 lien dans la bio »",
  },
  platform: {
    heading: "Pas juste un bot — une plateforme",
    sub: "Pilote-le depuis tes propres systèmes, ou bâtis ton produit par-dessus.",
    cards: [
      { icon: "🔌", title: "Une vraie REST API", body: "Génère une clé à portée limitée dans le dashboard et lis ton mod-log, liste tes serveurs ou pousse un changement de config depuis ton propre code — les mêmes actions que le dashboard, en HTTP. Lecture seule ou lecture-écriture, révocable en un clic." },
      { icon: "🧩", title: "Tes données, dans le dashboard", body: "Fais remonter les données propres à ton produit — tickets de support, facturation, n'importe quoi — directement dans le panneau opérateur. Le bot les récupère côté serveur depuis un endpoint que tu désignes, ou intègre ta page. Aucun secret n'atteint jamais le navigateur." },
      { icon: "⚙️", title: "Apporte ton propre backend", body: "Pointe le moteur de modération vers ton propre modèle ou ton système de comptes. Le classifieur IA, les skills /link et /balance — tout repose sur un contrat propre, si bien que le bot reste neutre par rapport au produit et que ta logique vient s'y brancher. Enterprise / white-label." },
    ],
    ctaDocs: "Lire la doc API",
    ctaKey: "Créer une clé",
    enterpriseNote: "Enterprise / white-label.",
  },
  pricing: {
    heading: "Tarifs simples",
    sub: "Commencez gratuitement. Passez à Premium quand vous voulez plus de marge — moins qu'un café par mois.",
    free: {
      name: "Free",
      price: "$0",
      period: "pour toujours",
      blurb: "Tout le nécessaire pour modérer Discord et Telegram. Sans carte bancaire.",
      features: [
        "Filtres liens, flood, raid & automod de contenu",
        "Jail, anti-nuke, journal de mod & cas",
        "Dashboard web + équipes",
        "Discord et Telegram, un seul compte",
        "Fonctions communauté (niveaux, tickets, giveaways, …)",
      ],
      cta: "Ouvrir le dashboard",
    },
    premium: {
      name: "Premium",
      price: "$2.99",
      period: "/ mois",
      altPrice: "$29.99",
      altPeriod: "/ an",
      altNote: "Meilleur rapport · environ $2.50 / mois",
      blurb: "Pour les communautés qui veulent plus de budget IA, des limites plus hautes et un support prioritaire.",
      features: [
        "Tout le plan Free",
        "Budget de modération IA plus élevé",
        "Limites de débit et de stockage plus hautes",
        "Support prioritaire",
        "Accès anticipé aux nouvelles fonctions Premium",
      ],
      cta: "Bientôt",
      badge: "Annuel rentable",
      featured: true,
      priceNote: "ou $29.99 facturé à l'année",
    },
    note: "Le paiement n'est pas encore en ligne — le bot est gratuit aujourd'hui. Les tarifs Premium sont fixés à $2.99/mois ou $29.99/an dès le lancement de la facturation.",
  },
  trust: {
    heading: "Conçu pour ne pas t'attirer d'ennuis",
    sub: "Un bot de modération qui se trompe est pire que pas de bot du tout. Celui-ci est pensé autour de ça.",
    cards: [
      { icon: "🕊️", title: "Les erreurs vont dans le sens sûr", body: "Chaque chemin incertain échoue du côté inoffensif : une IA lente laisse passer le message, et une vérification d'admin impossible à confirmer ne fait rien du tout plutôt que de retirer ses rôles à un vrai admin." },
      { icon: "↩️", title: "Réversible par conception", body: "Le jail photographie les rôles d'un membre et les lui rend à sa libération. Les strikes expirent. Rien de ce que fait le bot n'est une porte à sens unique." },
      { icon: "🔎", title: "Tout est consigné", body: "Des dossiers numérotés et une entrée de mod-log pour chaque action — qui, quoi, pourquoi, quand. Pas de suppression silencieuse que tu découvres via un membre furieux." },
    ],
  },
  faq: {
    heading: "Questions",
    items: [
      { q: "Il tourne vraiment sur Discord et Telegram ?", a: "Oui — et pas comme deux bots vissés ensemble. Le moteur de modération est indépendant de la plateforme ; Discord et Telegram sont deux portes d'entrée vers les mêmes règles, les mêmes réglages et le même historique. Un filtre que tu règles une fois se comporte pareil sur les deux." },
      { q: "Combien de temps prend la configuration ?", a: "Quelques minutes. Invite le bot, ouvre le dashboard, active les filtres que tu veux. Rien à installer, aucun serveur à louer et aucune base de données à faire tourner — on héberge tout." },
      { q: "Combien ça coûte ?", a: "Le cœur de la modération est gratuit pour toujours. Premium sera à $2.99 par mois ou $29.99 par an quand le paiement sera en ligne — plus de budget IA, des limites plus hautes et un support prioritaire. Vous pouvez utiliser le bot aujourd'hui sans carte." },
      { q: "La modération par IA va-t-elle signaler mes membres normaux ?", a: "Elle est délibérément conservatrice : les messages limites et anodins sont laissés tranquilles, et c'est toi qui écris la politique selon laquelle elle juge, serveur par serveur. Si le modèle est lent ou injoignable, le bot échoue en mode ouvert — il laisse passer le message plutôt que de sanctionner quelqu'un sur une supposition." },
      { q: "Mes modérateurs peuvent-ils aider sans que je leur remette les clés ?", a: "C'est exactement à ça que servent les équipes. Invite-les avec un rôle : les admins peuvent changer les réglages, les viewers ne peuvent que regarder. La propriété se transfère explicitement, et les admins de plateforme d'un serveur ne sont jamais mis à la porte." },
      { q: "Et si le bot se trompe ?", a: "Chaque action est un dossier numéroté dans le mod-log, tu vois donc exactement ce qui s'est passé et pourquoi. Les jails restaurent les rôles d'origine du membre quand tu les lèves, et les strikes expirent avec le temps au lieu de suivre quelqu'un pour toujours." },
    ],
  },
  closer: {
    heading: "Mets-le au travail sur ton serveur.",
    sub: "Connecte-toi, ajoute le bot, active ce dont tu as besoin. Ça prend quelques minutes.",
    cta: "Ouvrir le dashboard",
  },
  footer: {
    features: "Fonctionnalités",
    pricing: "Tarifs",
    terms: "Conditions",
    privacy: "Confidentialité",
    contact: "Contact",
    dashboard: "Dashboard",
  },
};

export default copy;
