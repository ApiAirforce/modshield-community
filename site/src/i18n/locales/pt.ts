import type { Copy } from "./en";

// Portuguese (Brazilian-neutral). Mirrors en.ts exactly; only values are translated.
// Code/product tokens (curl, mb_…, emoji) stay as-is.
const copy: Copy = {
  nav: {
    features: "Recursos",
    how: "Como funciona",
    platform: "Plataforma",
    pricing: "Preços",
    api: "API",
    faq: "FAQ",
    openDashboard: "Abrir painel",
  },
  hero: {
    eyebrow: "🛡️ Discord + Telegram · hospedado",
    title1: "Acabe com o spam, com os raids",
    title2: "e com o admin fora de controle.",
    sub: "Um motor de moderação com duas portas de entrada. Filtro de links, proteção contra flood e raid, uma jail à prova de fuga, anti-nuke e moderação por IA — para Discord e Telegram, a partir de um único painel. Nada para implantar.",
    ctaPrimary: "Abrir o painel",
    ctaSecondary: "Veja como funciona ↓",
    ctaInvite: "Adicionar ao Discord",
    note: "Sem cartão de crédito. Entre com Discord, Telegram ou um endereço de e-mail.",
  },
  features: {
    heading: "Tudo com que uma comunidade é realmente atacada",
    sub: "Oito defesas, ajustadas por servidor — nada de labirinto de configurações.",
    items: [
      { icon: "🔗", title: "Filtro de links e convites", body: "Elimina propaganda no instante em que ela aparece. Resolve convites desconhecidos do Discord (e vanity links) até o servidor real, mantém uma allowlist por servidor e escala reincidentes com strikes que expiram." },
      { icon: "🌊", title: "Filtro de flood e raid", body: "Detecta spam em rajada, spam entre canais e spam de conteúdo idêntico em uma única janela deslizante e, então, remove a rajada inteira em um único bulk delete, em vez de cem chamadas de ida e volta." },
      { icon: "🧹", title: "Automod de conteúdo", body: "Blocklists (trecho, palavra inteira ou regex), caps, spam de menções, spam de emojis, zalgo e flood de duplicatas — com exceções, e regexes compilados uma só vez para que um padrão patológico não trave o bot." },
      { icon: "🔒", title: "Jail à prova de fuga", body: "Faz um snapshot dos cargos do membro, remove-os e reaplica a jail se ele sair e voltar. Por tempo definido ou indefinido. No Telegram, as mesmas regras acionam uma restrição de supergrupo." },
      { icon: "🚨", title: "Proteção contra raid", body: "Um portão de entrada por idade da conta e avatar, além de um lockdown por velocidade de entradas que trava e triaria cada chegada até você liberá-lo." },
      { icon: "🧨", title: "Anti-nuke", body: "Vigia o audit log em busca de um admin apagando canais em massa ou banindo em massa, remove os cargos dele e alerta você. O owner e admins de confiança ficam isentos — e falha fechado, nunca por palpite." },
      { icon: "🤖", title: "Moderação por IA", body: "Moderação com consciência de contexto que lê o que uma regra não consegue: sarcasmo, assédio disfarçado, um golpe travestido de DM amigável. Modelo e política por servidor." },
      { icon: "📋", title: "Mod-log e casos", body: "Cada ação vira um caso numerado com registro no mod-log. Avisos escalam automaticamente para timeout, jail ou ban conforme a política que você definir." },
    ],
  },
  how: {
    heading: "No ar em minutos",
    sub: "Três passos. Sem servidor, sem banco de dados, sem implantação.",
    steps: [
      { title: "Adicione o bot", body: "Convide-o para o seu servidor do Discord ou adicione-o ao seu grupo do Telegram como admin. Esse é o único passo de configuração que existe." },
      { title: "Abra o painel", body: "Entre com Discord, Telegram ou um endereço de e-mail. Todo servidor que você administra aparece — as duas plataformas, uma só lista." },
      { title: "Ajuste uma vez", body: "Ative os filtros que quiser e defina os limites. Nada para implantar, nada para reiniciar — as mudanças entram em vigor na hora." },
    ],
  },
  dashboard: {
    heading: "Um painel. Todo o seu time.",
    lead: "Agrupe seus servidores em um time e dê aos seus moderadores exatamente o acesso que devem ter — sem entregar as chaves a ninguém.",
    bullets: [
      { b: "Cargos que significam algo:", t: "owner comanda o time, admin edita configurações, viewer é realmente somente leitura." },
      { b: "Convite por link ou e-mail", t: "— de uso único, com expiração, vinculado a um endereço se você quiser." },
      { b: "Admins da plataforma nunca ficam de fora", t: "— agrupar um servidor não o confisca." },
      { b: "Discord e Telegram lado a lado", t: "no mesmo seletor de servidores." },
    ],
  },
  ai: {
    heading: "O filtro que lê nas entrelinhas.",
    lead: "Listas de palavras-chave pegam o spam de ontem. A moderação por IA julga a mensagem no contexto — conforme uma política que você escreve, por servidor.",
    bullets: [
      { b: "Suas regras, suas palavras", t: "— a política é um prompt em linguagem clara que você controla." },
      { b: "Conservadora por concepção", t: "— mensagens no limite ou inofensivas ficam intocadas." },
      { b: "Falha aberta", t: "— se o modelo estiver lento ou fora do ar, a mensagem passa. Ele nunca pune por palpite." },
      { b: "Limitada", t: "— um teto diário rígido por servidor, além de pré-filtros para que mensagens triviais nunca cheguem até ela." },
    ],
    verdictScamText: "“me chama na dm pra um presente de nitro grátis 🎁 link na bio”",
  },
  platform: {
    heading: "Não é só um bot — é uma plataforma",
    sub: "Comande-o a partir dos seus próprios sistemas ou construa o seu produto em cima dele.",
    cards: [
      { icon: "🔌", title: "Uma REST API de verdade", body: "Crie uma chave com escopo no painel e leia seu mod-log, liste seus servidores ou envie uma mudança de config a partir do seu próprio código — as mesmas ações que o painel executa, via HTTP. Somente leitura ou leitura e escrita, revogável em um clique." },
      { icon: "🧩", title: "Seus dados, no painel", body: "Exiba os dados do seu próprio produto — tickets de suporte, cobrança, o que for — direto dentro do painel do operador. O bot os busca no lado do servidor a partir de um endpoint que você indica, ou incorpora a sua página. Nenhum segredo jamais chega ao navegador." },
      { icon: "⚙️", title: "Traga o seu próprio backend", body: "Aponte o motor de moderação para o seu próprio modelo ou sistema de contas. O classificador de IA, as skills /link e /balance — tudo fica atrás de um contrato limpo, para que o bot permaneça neutro em relação ao produto e a sua lógica se acople. Enterprise / white-label." },
    ],
    ctaDocs: "Ler a documentação da API",
    ctaKey: "Criar uma chave",
    enterpriseNote: "Enterprise / white-label.",
  },
  pricing: {
    heading: "Preços simples",
    sub: "Comece grátis. Faça upgrade quando quiser mais espaço — menos que um café por mês.",
    free: {
      name: "Free",
      price: "$0",
      period: "para sempre",
      blurb: "Tudo o que precisa para moderar Discord e Telegram. Sem cartão.",
      features: [
        "Filtro de links, flood, raid e automod de conteúdo",
        "Jail, anti-nuke, mod-log e casos",
        "Painel web + equipas",
        "Discord e Telegram, uma conta",
        "Funções de comunidade (níveis, tickets, sorteios, …)",
      ],
      cta: "Abrir o painel",
    },
    premium: {
      name: "Premium",
      price: "$2.99",
      period: "/ mês",
      altPrice: "$29.99",
      altPeriod: "/ ano",
      altNote: "Melhor valor · cerca de $2.50 / mês",
      blurb: "Para comunidades que querem mais orçamento de IA, limites mais altos e suporte prioritário.",
      features: [
        "Tudo do Free",
        "Orçamento maior de moderação com IA",
        "Limites de taxa e armazenamento mais altos",
        "Suporte prioritário",
        "Acesso antecipado a novas funções Premium",
      ],
      cta: "Em breve",
      badge: "Anual compensa",
      featured: true,
      priceNote: "ou $29.99 cobrado anualmente",
    },
    note: "O checkout ainda não está ativo — o bot é gratuito hoje. Os preços Premium ficam em $2.99/mês ou $29.99/ano quando a faturação arrancar.",
  },
  trust: {
    heading: "Feito para não te meter em encrenca",
    sub: "Um bot de moderação que erra o alvo é pior que nenhum. Este foi projetado em torno disso.",
    cards: [
      { icon: "🕊️", title: "Falhas erram para o lado seguro", body: "Todo caminho incerto falha na direção inofensiva: uma IA lenta deixa a mensagem passar, e uma verificação de admin não confirmável prefere não fazer nada a remover os cargos de um admin de verdade." },
      { icon: "↩️", title: "Reversível por concepção", body: "A jail faz um snapshot dos cargos de um membro e os devolve na soltura. Strikes expiram. Nada do que o bot faz é uma via de mão única." },
      { icon: "🔎", title: "Tudo fica registrado", body: "Casos numerados e um registro no mod-log para cada ação — quem, o quê, por quê, quando. Sem exclusões silenciosas das quais você só descobre por um membro irritado." },
    ],
  },
  faq: {
    heading: "Perguntas",
    items: [
      { q: "Ele realmente roda no Discord e no Telegram?", a: "Sim — e não como dois bots parafusados um no outro. O motor de moderação é independente de plataforma; Discord e Telegram são duas portas de entrada para as mesmas regras, as mesmas configurações e o mesmo histórico. Um filtro que você ajusta uma vez se comporta igual nos dois." },
      { q: "Quanto tempo leva a configuração?", a: "Minutos. Convide o bot, abra o painel, ative os filtros que quiser. Não há nada para instalar, nenhum servidor para alugar e nenhum banco de dados para operar — nós hospedamos tudo." },
      { q: "Quanto custa?", a: "O núcleo de moderação é grátis para sempre. O Premium custará $2.99 por mês ou $29.99 por ano quando o pagamento estiver ativo — mais orçamento de IA, limites mais altos e suporte prioritário. Hoje pode usar o bot sem cartão." },
      { q: "A moderação por IA vai sinalizar meus membros comuns?", a: "Ela é deliberadamente conservadora: mensagens no limite e inofensivas ficam intocadas, e você escreve a política contra a qual ela julga, por servidor. Se o modelo estiver lento ou inacessível, o bot falha aberto — libera a mensagem em vez de punir alguém por palpite." },
      { q: "Meus moderadores podem ajudar sem que eu entregue as chaves?", a: "É exatamente para isso que servem os times. Convide-os com um cargo: admins podem alterar configurações, viewers só podem olhar. A titularidade é transferida de forma explícita, e os próprios admins de plataforma de um servidor nunca ficam de fora." },
      { q: "E se o bot errar em algo?", a: "Cada ação é um caso numerado no mod-log, então você vê exatamente o que aconteceu e por quê. As jails restauram os cargos originais do membro quando você as remove, e strikes expiram com o tempo, em vez de perseguir alguém para sempre." },
    ],
  },
  closer: {
    heading: "Coloque-o para trabalhar no seu servidor.",
    sub: "Entre, adicione o bot, ative o que precisar. Leva minutos.",
    cta: "Abrir o painel",
  },
  footer: {
    features: "Recursos",
    pricing: "Preços",
    terms: "Termos",
    privacy: "Privacidade",
    contact: "Contato",
    dashboard: "Painel",
  },
};

export default copy;
