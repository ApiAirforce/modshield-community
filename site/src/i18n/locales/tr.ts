import type { Copy } from "./en";

// Turkish. Mirrors en.ts exactly; only values are translated. Code/product tokens
// (curl, mb_…, emoji) stay as-is.
const copy: Copy = {
  nav: {
    features: "Özellikler",
    how: "Nasıl çalışır",
    platform: "Platform",
    pricing: "Fiyatlar",
    api: "API",
    faq: "SSS",
    openDashboard: "Panele git",
  },
  hero: {
    eyebrow: "🛡️ Discord + Telegram · barındırmalı",
    title1: "Spam'i, baskınları",
    title2: "ve çığırından çıkan admini durdurun.",
    sub: "İki kapılı tek bir moderasyon motoru. Link filtresi, flood ve baskın koruması, kaçış geçirmez bir hapishane, anti-nuke ve yapay zekâ moderasyonu — Discord ve Telegram için, tek bir panelden. Dağıtacak hiçbir şey yok.",
    ctaPrimary: "Panele git",
    ctaSecondary: "Nasıl çalıştığını gör ↓",
    ctaInvite: "Discord'a ekle",
    note: "Kredi kartı yok. Discord, Telegram veya bir e-posta adresiyle giriş yapın.",
  },
  features: {
    heading: "Bir topluluğa gerçekten saldıran her şey",
    sub: "Sekiz savunma, sunucu başına ayarlanır — bir ayar labirenti değil.",
    items: [
      { icon: "🔗", title: "Link ve davet filtresi", body: "Reklamı düştüğü an temizler. Bilinmeyen Discord davetlerini (ve vanity linkleri) gerçek sunucusuna çözümler, sunucu başına bir izin listesi tutar ve tekrar suç işleyenleri zamanla eriyen ihlal puanlarıyla kademeli olarak cezalandırır." },
      { icon: "🌊", title: "Flood ve baskın filtresi", body: "Ani spam patlamalarını, kanallar arası spam'i ve aynı içerikli spam'i tek bir kayan pencerede yakalar, ardından yüzlerce ayrı işlem yerine tüm patlamayı tek bir toplu silmeyle kaldırır." },
      { icon: "🧹", title: "İçerik automod'u", body: "Engelleme listeleri (alt dize, tam kelime veya regex), büyük harf, mention-spam, emoji-spam, zalgo ve tekrar flood'u — istisnalarla birlikte, ve regex'ler bir kez derlenir, böylece patolojik bir kalıp botu yavaşlatamaz." },
      { icon: "🔒", title: "Kaçış geçirmez hapishane", body: "Üyenin rollerinin anlık görüntüsünü alır, onları söker ve üye ayrılıp geri gelirse hapishaneyi yeniden uygular. Süreli veya süresiz. Telegram'da aynı kurallar bir süper grup kısıtlamasını sürer." },
      { icon: "🚨", title: "Baskın koruması", body: "Hesap yaşı ve avatara göre bir katılım kapısı, artı devreye kilitlenen ve siz kaldırana kadar her yeni geleni tarayan bir katılım hızı kilitlenmesi." },
      { icon: "🧨", title: "Anti-nuke", body: "Kanalları toplu silen veya toplu banlayan bir admin için denetim kaydını izler, o adminin rollerini söker ve sizi uyarır. Sahip ve güvenilen adminler muaftır — ve tahmine dayanmaz, güvenli tarafa doğru başarısız olur." },
      { icon: "🤖", title: "Yapay zekâ moderasyonu", body: "Bir kuralın okuyamadığını okuyan, bağlama duyarlı moderasyon: alaycılık, şifreli taciz, dostça bir DM kılığına girmiş bir dolandırıcılık. Sunucu başına model ve politika." },
      { icon: "📋", title: "Mod-log ve vakalar", body: "Her eylem, mod-log kaydıyla numaralandırılmış bir vaka olur. Uyarılar, belirlediğiniz politikaya göre otomatik olarak timeout'a, hapishaneye veya bana yükselir." },
    ],
  },
  how: {
    heading: "Dakikalar içinde canlı",
    sub: "Üç adım. Sunucu yok, veritabanı yok, dağıtım yok.",
    steps: [
      { title: "Botu ekleyin", body: "Discord sunucunuza davet edin veya Telegram grubunuza admin olarak ekleyin. Var olan tek kurulum adımı budur." },
      { title: "Paneli açın", body: "Discord, Telegram veya bir e-posta adresiyle giriş yapın. Yönettiğiniz her sunucu görünür — iki platform, tek liste." },
      { title: "Bir kez ayarlayın", body: "İstediğiniz filtreleri açın ve eşikleri belirleyin. Dağıtacak bir şey yok, yeniden başlatacak bir şey yok — değişiklikler anında etkili olur." },
    ],
  },
  dashboard: {
    heading: "Tek panel. Tüm ekibiniz.",
    lead: "Sunucularınızı bir ekipte toplayın ve moderatörlerinize tam olarak sahip olmaları gereken erişimi verin — kimseye anahtarları teslim etmeden.",
    bullets: [
      { b: "Bir anlam ifade eden roller:", t: "sahip ekibi yönetir, admin ayarları düzenler, izleyici gerçekten yalnızca okuma yetkisine sahiptir." },
      { b: "Link veya e-postayla davet", t: "— tek kullanımlık, süresi dolan, isterseniz bir adrese sabitlenmiş." },
      { b: "Platform adminleri asla dışarıda bırakılmaz", t: "— bir sunucuyu gruplamak ona el koymaz." },
      { b: "Discord ve Telegram yan yana", t: "aynı sunucu seçicide." },
    ],
  },
  ai: {
    heading: "Satır aralarını okuyan filtre.",
    lead: "Anahtar kelime listeleri dünün spam'ini yakalar. Yapay zekâ moderasyonu mesajı bağlam içinde değerlendirir — sunucu başına, sizin yazdığınız bir politikaya karşı.",
    bullets: [
      { b: "Sizin kurallarınız, sizin sözcükleriniz", t: "— politika, kontrolünüzdeki sade dilde bir prompt'tur." },
      { b: "Tasarımdan gelen ihtiyatlılık", t: "— sınırdaki veya zararsız mesajlara dokunulmaz." },
      { b: "Güvenli tarafa başarısız olur", t: "— model yavaşsa veya çökmüşse, mesaj geçer. Asla tahmine dayanarak cezalandırmaz." },
      { b: "Sınırlı", t: "— sunucu başına sert bir günlük üst sınır, artı önemsiz mesajların ona hiç ulaşmaması için ön filtreler." },
    ],
    verdictScamText: "“bedava bir nitro hediyesi için bana dm at 🎁 link bio'da”",
  },
  platform: {
    heading: "Sadece bir bot değil — bir platform",
    sub: "Onu kendi sistemlerinizden yönetin veya ürününüzü üzerine inşa edin.",
    cards: [
      { icon: "🔌", title: "Gerçek bir REST API", body: "Panelde kapsamlı bir anahtar üretin ve mod-log'unuzu okuyun, sunucularınızı listeleyin veya kendi kodunuzdan bir yapılandırma değişikliği gönderin — panelin yaptığı aynı eylemler, HTTP üzerinden. Yalnızca okuma veya okuma-yazma, tek tıkla iptal edilebilir." },
      { icon: "🧩", title: "Verileriniz, panelde", body: "Ürününüzün kendi verilerini — destek talepleri, faturalama, her şey — doğrudan operatör panelinin içinde gösterin. Bot bunları belirlediğiniz bir uç noktadan sunucu tarafında çeker veya sayfanızı gömer. Hiçbir sır asla tarayıcıya ulaşmaz." },
      { icon: "⚙️", title: "Kendi backend'inizi getirin", body: "Moderasyon motorunu kendi modelinize veya hesap sisteminize yönlendirin. Yapay zekâ sınıflandırıcısı, /link ve /balance becerileri — hepsi temiz bir sözleşmenin arkasında durur, böylece bot ürün-tarafsız kalır ve sizin mantığınız üzerine kenetlenir. Enterprise / white-label." },
    ],
    ctaDocs: "API belgelerini okuyun",
    ctaKey: "Anahtar oluşturun",
    enterpriseNote: "Enterprise / white-label.",
  },
  pricing: {
    heading: "Basit fiyatlandırma",
    sub: "Ücretsiz başla. Daha fazla alan istediğinde yükselt — ayda bir kahveden ucuz.",
    free: {
      name: "Free",
      price: "$0",
      period: "sonsuza dek",
      blurb: "Discord ve Telegram'ı yönetmek için ihtiyacın olan her şey. Kart gerekmez.",
      features: [
        "Link, flood, raid ve içerik automod",
        "Jail, anti-nuke, mod-log ve vakalar",
        "Web paneli + ekipler",
        "Discord ve Telegram, tek hesap",
        "Topluluk özellikleri (seviye, bilet, çekiliş, …)",
      ],
      cta: "Paneli aç",
    },
    premium: {
      name: "Premium",
      price: "$2.99",
      period: "/ ay",
      altPrice: "$29.99",
      altPeriod: "/ yıl",
      altNote: "En iyi değer · ayda yaklaşık $2.50",
      blurb: "Daha fazla yapay zekâ bütçesi, yüksek limitler ve öncelikli destek isteyen topluluklar için.",
      features: [
        "Free'deki her şey",
        "Daha yüksek yapay zekâ moderasyon bütçesi",
        "Daha yüksek hız ve depolama limitleri",
        "Öncelikli destek",
        "Yeni Premium özelliklere erken erişim",
      ],
      cta: "Yakında",
      badge: "Yıllık avantajlı",
      featured: true,
      priceNote: "veya yıllık $29.99",
    },
    note: "Ödeme henüz canlı değil — bot bugün ücretsiz kullanılabilir. Premium fiyatları faturalama başladığında $2.99/ay veya $29.99/yıl olacak.",
  },
  trust: {
    heading: "Sizi başınıza dert açmayacak şekilde kuruldu",
    sub: "Yanlış ateşlenen bir moderasyon botu, hiç olmamasından beterdir. Bu, tam da bunun etrafında tasarlandı.",
    cards: [
      { icon: "🕊️", title: "Yanlış yöndeki hatalar güvenlidir", body: "Her belirsiz yol zararsız yönde başarısız olur: yavaş bir yapay zekâ mesajı geçirir, doğrulanamayan bir admin sorgusu ise gerçek bir adminin rollerini sökmek yerine hiçbir eylem yapmaz." },
      { icon: "↩️", title: "Tasarımdan geri alınabilir", body: "Hapishane, bir üyenin rollerinin anlık görüntüsünü alır ve serbest bırakınca geri verir. İhlal puanları zamanla erir. Botun yaptığı hiçbir şey tek yönlü bir kapı değildir." },
      { icon: "🔎", title: "Her şey kayıt altında", body: "Her eylem için numaralandırılmış vakalar ve bir mod-log kaydı — kim, ne, neden, ne zaman. Öfkeli bir üyeden öğrendiğiniz sessiz silmeler yok." },
    ],
  },
  faq: {
    heading: "Sorular",
    items: [
      { q: "Gerçekten hem Discord hem Telegram'da mı çalışıyor?", a: "Evet — ve birbirine cıvatalanmış iki bot olarak değil. Moderasyon motoru platformdan bağımsızdır; Discord ve Telegram, aynı kurallara, aynı ayarlara ve aynı geçmişe açılan iki kapıdır. Bir kez ayarladığınız bir filtre, ikisinde de aynı şekilde davranır." },
      { q: "Kurulum ne kadar sürüyor?", a: "Dakikalar. Botu davet edin, paneli açın, istediğiniz filtreleri açın. Kurulacak bir şey, kiralanacak bir sunucu ve işletilecek bir veritabanı yok — hepsini biz barındırıyoruz." },
      { q: "Ne kadar?", a: "Temel moderasyon sonsuza dek ücretsiz. Premium, ödeme açıldığında ayda $2.99 veya yılda $29.99 olacak — daha fazla yapay zekâ bütçesi, yüksek limitler ve öncelikli destek. Bugün botu kart olmadan kullanabilirsin." },
      { q: "Yapay zekâ moderasyonu normal üyelerimi işaretler mi?", a: "Kasıtlı olarak ihtiyatlıdır: sınırdaki ve zararsız mesajlara dokunulmaz ve karşısında yargıladığı politikayı sunucu başına siz yazarsınız. Model yavaşsa veya erişilemezse bot güvenli tarafa başarısız olur — birini tahmine dayanarak cezalandırmak yerine mesaja izin verir." },
      { q: "Moderatörlerim, ben anahtarları teslim etmeden yardım edebilir mi?", a: "Ekipler tam da bunun içindir. Onları bir rolle davet edin: adminler ayarları değiştirebilir, izleyiciler yalnızca bakabilir. Sahiplik açıkça devredilir ve bir sunucunun kendi platform adminleri asla dışarıda bırakılmaz." },
      { q: "Bot bir şeyi yanlış yaparsa ne olur?", a: "Her eylem mod-log'da numaralandırılmış bir vakadır, böylece tam olarak ne olduğunu ve neden olduğunu görebilirsiniz. Hapishaneler, kaldırdığınızda üyenin orijinal rollerini geri yükler ve ihlal puanları birini sonsuza dek takip etmek yerine zamanla erir." },
    ],
  },
  closer: {
    heading: "Onu sunucunuzda iş başına koyun.",
    sub: "Giriş yapın, botu ekleyin, ihtiyacınız olanı açın. Dakikalar sürer.",
    cta: "Panele git",
  },
  footer: {
    features: "Özellikler",
    pricing: "Fiyatlar",
    terms: "Şartlar",
    privacy: "Gizlilik",
    contact: "İletişim",
    dashboard: "Panel",
  },
};

export default copy;
