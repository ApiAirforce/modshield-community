import type { Copy } from "./en";

// Spanish. Mirrors en.ts exactly; only values are translated. Code/product tokens
// (curl, mb_…, emoji) stay as-is.
const copy: Copy = {
  nav: {
    features: "Funciones",
    how: "Cómo funciona",
    platform: "Plataforma",
    pricing: "Precios",
    api: "API",
    faq: "FAQ",
    openDashboard: "Abrir panel",
  },
  hero: {
    eyebrow: "🛡️ Discord + Telegram · alojado",
    title1: "Adiós al spam, a los raids",
    title2: "y al admin que se descontrola.",
    sub: "Un motor de moderación con dos puertas de entrada. Filtro de enlaces, protección anti-flood y anti-raid, una cárcel a prueba de fugas, anti-nuke y moderación con IA — para Discord y Telegram, desde un único panel. Nada que desplegar.",
    ctaPrimary: "Abrir el panel",
    ctaSecondary: "Mira cómo funciona ↓",
    ctaInvite: "Añadir a Discord",
    note: "Sin tarjeta de crédito. Inicia sesión con Discord, Telegram o una dirección de correo.",
  },
  features: {
    heading: "Todo aquello con lo que de verdad atacan a una comunidad",
    sub: "Ocho defensas, ajustadas por servidor — no un laberinto de opciones.",
    items: [
      { icon: "🔗", title: "Filtro de enlaces e invitaciones", body: "Elimina la publicidad en el instante en que aparece. Resuelve invitaciones de Discord desconocidas (y enlaces vanity) hasta su servidor real, mantiene una lista de permitidos por servidor y escala a los reincidentes con strikes que caducan." },
      { icon: "🌊", title: "Filtro anti-flood y anti-raid", body: "Detecta el spam en ráfaga, el spam entre canales y el spam de contenido idéntico en una única ventana deslizante, y luego elimina toda la ráfaga con un solo borrado en bloque en vez de cien llamadas." },
      { icon: "🧹", title: "Automod de contenido", body: "Listas de bloqueo (subcadena, palabra completa o regex), mayúsculas, spam de menciones, spam de emojis, zalgo y flood de duplicados — con excepciones, y las regex compiladas una sola vez para que un patrón patológico no pueda bloquear el bot." },
      { icon: "🔒", title: "Cárcel a prueba de fugas", body: "Guarda una instantánea de los roles del miembro, se los retira y vuelve a aplicar la cárcel si se va y regresa. Temporal o indefinida. En Telegram las mismas reglas impulsan una restricción de supergrupo." },
      { icon: "🚨", title: "Protección anti-raid", body: "Un filtro de entrada por antigüedad de la cuenta y avatar, más un bloqueo por velocidad de entradas que se activa y revisa cada llegada hasta que lo levantas." },
      { icon: "🧨", title: "Anti-nuke", body: "Vigila el registro de auditoría por si un admin borra canales en masa o banea en masa, le retira los roles y te avisa. El propietario y los admins de confianza quedan exentos — y falla de forma segura, nunca por sospecha." },
      { icon: "🤖", title: "Moderación con IA", body: "Moderación consciente del contexto que lee lo que una regla no puede: el sarcasmo, el acoso en clave, una estafa disfrazada de MD amistoso. Modelo y política por servidor." },
      { icon: "📋", title: "Registro y casos de moderación", body: "Cada acción se convierte en un caso numerado con su entrada en el registro. Las advertencias escalan automáticamente a timeout, cárcel o ban según la política que definas." },
    ],
  },
  how: {
    heading: "En marcha en minutos",
    sub: "Tres pasos. Sin servidor, sin base de datos, sin despliegue.",
    steps: [
      { title: "Añade el bot", body: "Invítalo a tu servidor de Discord o añádelo como admin a tu grupo de Telegram. Ese es el único paso de configuración que hay." },
      { title: "Abre el panel", body: "Inicia sesión con Discord, Telegram o una dirección de correo. Cada servidor que administras aparece — ambas plataformas, una sola lista." },
      { title: "Ajústalo una vez", body: "Activa los filtros que quieras y fija los umbrales. Nada que desplegar, nada que reiniciar — los cambios surten efecto al instante." },
    ],
  },
  dashboard: {
    heading: "Un panel. Todo tu equipo.",
    lead: "Agrupa tus servidores en un equipo y da a tus moderadores exactamente el acceso que deben tener — sin entregarle las llaves a nadie.",
    bullets: [
      { b: "Roles que significan algo:", t: "el owner dirige el equipo, el admin edita los ajustes, el viewer es realmente de solo lectura." },
      { b: "Invita por enlace o correo", t: "— de un solo uso, con caducidad, vinculado a una dirección si quieres." },
      { b: "Los admins de la plataforma nunca quedan fuera", t: "— agrupar un servidor no lo confisca." },
      { b: "Discord y Telegram uno al lado del otro", t: "en el mismo selector de servidores." },
    ],
  },
  ai: {
    heading: "El filtro que lee entre líneas.",
    lead: "Las listas de palabras clave atrapan el spam de ayer. La moderación con IA juzga el mensaje en su contexto — frente a una política que tú escribes, por servidor.",
    bullets: [
      { b: "Tus reglas, tus palabras", t: "— la política es un prompt en lenguaje claro que tú controlas." },
      { b: "Conservadora por diseño", t: "— los mensajes dudosos o inofensivos se dejan en paz." },
      { b: "Falla de forma abierta", t: "— si el modelo va lento o está caído, el mensaje pasa. Nunca castiga por sospecha." },
      { b: "Acotada", t: "— un límite diario estricto por servidor, más prefiltros para que los mensajes triviales nunca lleguen a ella." },
    ],
    verdictScamText: "«escríbeme por MD para un regalo de nitro gratis 🎁 enlace en la bio»",
  },
  platform: {
    heading: "No solo un bot — una plataforma",
    sub: "Contrólalo desde tus propios sistemas o construye tu producto encima de él.",
    cards: [
      { icon: "🔌", title: "Una REST API de verdad", body: "Genera una clave con permisos acotados en el panel y lee tu registro de moderación, lista tus servidores o envía un cambio de configuración desde tu propio código — las mismas acciones que ejecuta el panel, por HTTP. Solo lectura o lectura-escritura, revocable con un clic." },
      { icon: "🧩", title: "Tus datos, en el panel", body: "Muestra los datos de tu propio producto — tickets de soporte, facturación, lo que sea — directamente dentro del panel del operador. El bot los obtiene del lado del servidor desde un endpoint que tú indicas, o incrusta tu página. Ningún secreto llega jamás al navegador." },
      { icon: "⚙️", title: "Trae tu propio backend", body: "Apunta el motor de moderación a tu propio modelo o sistema de cuentas. El clasificador de IA, las skills de /link y /balance — todo se apoya en un contrato limpio, de modo que el bot se mantiene neutral respecto al producto y tu lógica se acopla. Enterprise / white-label." },
    ],
    ctaDocs: "Leer la documentación de la API",
    ctaKey: "Crear una clave",
    enterpriseNote: "Enterprise / white-label.",
  },
  pricing: {
    heading: "Precios simples",
    sub: "Empieza gratis. Mejora cuando quieras más margen — menos que un café al mes.",
    free: {
      name: "Free",
      price: "$0",
      period: "para siempre",
      blurb: "Todo lo que necesitas para moderar Discord y Telegram. Sin tarjeta.",
      features: [
        "Filtro de enlaces, flood, raid y automod de contenido",
        "Jail, anti-nuke, mod-log y casos",
        "Panel web + equipos",
        "Discord y Telegram, una cuenta",
        "Funciones de comunidad (niveles, tickets, sorteos, …)",
      ],
      cta: "Abrir el panel",
    },
    premium: {
      name: "Premium",
      price: "$2.99",
      period: "/ mes",
      altPrice: "$29.99",
      altPeriod: "/ año",
      altNote: "Mejor valor · unos $2.50 / mes",
      blurb: "Para comunidades que quieren más presupuesto de IA, límites más altos y soporte prioritario.",
      features: [
        "Todo lo de Free",
        "Mayor presupuesto de moderación con IA",
        "Límites de tasa y almacenamiento más altos",
        "Soporte prioritario",
        "Acceso anticipado a nuevas funciones Premium",
      ],
      cta: "Próximamente",
      badge: "Anual conviene",
      featured: true,
      priceNote: "o $29.99 facturado al año",
    },
    note: "El checkout aún no está activo — el bot se puede usar gratis hoy. Los precios Premium quedan en $2.99/mes o $29.99/año cuando arranque la facturación.",
  },
  trust: {
    heading: "Diseñado para no meterte en líos",
    sub: "Un bot de moderación que se equivoca es peor que ninguno. Este está construido en torno a esa idea.",
    cards: [
      { icon: "🕊️", title: "Los fallos van en la dirección segura", body: "Todo camino incierto falla hacia lo inofensivo: una IA lenta deja pasar el mensaje, y una comprobación de admin no verificable no hace nada en absoluto antes que retirarle los roles a un admin real." },
      { icon: "↩️", title: "Reversible por diseño", body: "La cárcel guarda una instantánea de los roles de un miembro y se los devuelve al soltarlo. Los strikes caducan. Nada de lo que hace el bot es una calle de un solo sentido." },
      { icon: "🔎", title: "Todo queda registrado", body: "Casos numerados y una entrada en el registro de moderación por cada acción — quién, qué, por qué y cuándo. Sin borrados silenciosos de los que te enteras por un miembro enfadado." },
    ],
  },
  faq: {
    heading: "Preguntas",
    items: [
      { q: "¿De verdad funciona en Discord y Telegram?", a: "Sí — y no como dos bots atornillados uno al otro. El motor de moderación es independiente de la plataforma; Discord y Telegram son dos puertas de entrada a las mismas reglas, los mismos ajustes y el mismo historial. Un filtro que ajustas una vez se comporta igual en ambos." },
      { q: "¿Cuánto tarda la configuración?", a: "Minutos. Invita al bot, abre el panel, activa los filtros que quieras. No hay nada que instalar, ningún servidor que alquilar ni ninguna base de datos que gestionar — lo alojamos todo nosotros." },
      { q: "¿Cuánto cuesta?", a: "El núcleo de moderación es gratis para siempre. Premium costará $2.99 al mes o $29.99 al año cuando el pago esté activo — más presupuesto de IA, límites más altos y soporte prioritario. Hoy puedes usar el bot sin tarjeta." },
      { q: "¿La moderación con IA marcará a mis miembros normales?", a: "Es deliberadamente conservadora: los mensajes dudosos e inofensivos se dejan en paz, y tú escribes la política contra la que juzga, por servidor. Si el modelo va lento o no está disponible, el bot falla de forma abierta — deja pasar el mensaje en vez de castigar a alguien por sospecha." },
      { q: "¿Pueden ayudar mis moderadores sin que yo entregue las llaves?", a: "Para eso están los equipos. Invítalos con un rol: los admins pueden cambiar ajustes, los viewers solo pueden mirar. La propiedad se transfiere de forma explícita, y los propios admins de plataforma de un servidor nunca quedan fuera." },
      { q: "¿Y si el bot se equivoca en algo?", a: "Cada acción es un caso numerado en el registro de moderación, así que puedes ver exactamente qué pasó y por qué. Las cárceles restauran los roles originales del miembro cuando las levantas, y los strikes caducan con el tiempo en vez de perseguir a alguien para siempre." },
    ],
  },
  closer: {
    heading: "Ponlo a trabajar en tu servidor.",
    sub: "Inicia sesión, añade el bot, activa lo que necesites. Cuestión de minutos.",
    cta: "Abrir el panel",
  },
  footer: {
    features: "Funciones",
    pricing: "Precios",
    terms: "Términos",
    privacy: "Privacidad",
    contact: "Contacto",
    dashboard: "Panel",
  },
};

export default copy;
