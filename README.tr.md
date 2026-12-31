# jubbio-rs

[English](README.md) | Türkçe

Rust ile Jubbio botu yazmak için async bir kitaplık.

Bu bir topluluk projesi. Jubbio tarafından yapılmadı, desteklenmiyor ve onaylanmadı. Jubbio adı ve markaları sahiplerine aittir.

## Neler çalışıyor?

- **Mesajlar:** gönderme, düzenleme, silme, toplu silme, listeleme, dosya ekleme, sabitleme ve tepki verme. Tepkilerde emojinin `:shortcode:` hâlini kullanman gerekiyor.
- **DM'ler:** bir kullanıcıya ya da zaten açık olan bir DM kanalına.
- **Slash komutları:** genel veya sunucuya özel komut ekleme, listeleme, değiştirme ve silme. Bunlar için uygulama ID'si lazım.
- **Komut sistemi:** her slash komutu, buton, menü ya da modal için bir fonksiyon yazıp `ctx.reply("Selam!")` ile cevap verirsin.
- **Etkileşimler:** cevap verme, erteleme, cevabı düzenleme veya silme, ardından yeni mesaj gönderme. Dosya da ekleyebilirsin. Komut seçeneklerini, menüleri ve modalları okumak için hazır metotlar var.
- **Sunucu yönetimi:** kanallar ve izinleri, roller, üyeler, susturma, atma, banlama, davetler, webhook'lar ve denetim kaydı.
- **Gateway:** tipli olaylar, intent'ler, heartbeat ve otomatik yeniden bağlanma. Daha seyrek görülen olaylar `Event::Other` olarak gelir.
- **Ses:** kanala katılma, ses çalma, ayrılma. Çalarda şarkı sırası, duraklatma, geçme ve ses seviyesi var. `voice` özelliğini açman gerekiyor.
- **Builder'lar:** embed, buton, menü, modal, metin kutusu ve slash komutu için. Hepsi düz JSON üretir.

Jubbio bir isteği hız sınırına takarsa istemci bekleyip en fazla üç kez yeniden dener.

Modellerde sık kullanılan alanların tipi belli, geri kalan her şey `extra` içinde durur. Ayrıca küçük bir olay kayıt yapısı, kanal tabanlı bir toplayıcı ve izinler için bir tip var.

Eksikler de var. Kopan bir gateway bağlantısı kaldığı yerden devam ettirilemiyor. Sharding modülü de sadece shard'ları planlıyor, süreçleri başlatmak sana kalıyor.

### Ne kadar test edildi?

Resmî `@jubbio/core` 2.0.1 ve `@jubbio/voice` 2.0.6 paketlerinin kaynak kodunu takip ettim. Testler bilgisayardaki sahte sunucularla çalışıyor. Gerçek API'de girişi, gateway bağlantısını, slash komutu kaydetmeyi ve komuta cevap vermeyi doğruladım. **Kanala mesaj gönderme, dosya yükleme, sunucu yönetimi, ses ve müzik çalar orada henüz denenmedi**, yani pürüz çıkabilir.

## Kurulum

```bash
cargo add jubbio-rs serde_json
cargo add tokio --features macros,rt-multi-thread
```

Ses de istiyorsan `cargo add jubbio-rs --features voice` çalıştır, ama önce [Ses](#ses) bölümünü oku.

## Hızlı başlangıç

```rust
use jubbio_rs::{Client, CreateMessage};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;

    let payload = serde_json::to_value(CreateMessage::new("Hello from Rust!"))?;
    client.rest
        .create_message("GUILD_ID", "CHANNEL_ID", &payload)
        .await?;

    Ok(())
}
```

Token'ı ortam değişkeninde tut. Commit'lere ve hata bildirimlerine koyma.

## Slash komutları ve butonlar

```rust
use jubbio_rs::{
    builders::SlashCommandBuilder,
    commands::{Commands, Context, HandlerResult},
    Client,
};

async fn ping(ctx: Context) -> HandlerResult {
    ctx.reply("Pong!").await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;
    Commands::new()
        .command(SlashCommandBuilder::new("ping", "Replies with Pong!"), ping)
        .run(client, Some("GUILD_ID"))
        .await?;
    Ok(())
}
```

`run` bağlanır, komutları kaydeder ve fonksiyonlarını çağırır. Komutları genel olarak kaydetmek istersen sunucu ID'si yerine `None` ver.

- `ctx.reply(...)` yazı, embed ya da butonlu bir `CreateMessage` alır. `ctx.reply_private(...)` cevabı sadece kullanıcıya gösterir.
- İşin biraz sürecekse önce `ctx.defer()`, bitince `ctx.reply(...)` çağır.
- `ctx.show_modal(...)` form açar, `ctx.update(...)` butonun bulunduğu mesajı değiştirir.
- `.component("close", close)` bir butonu ya da menüyü, `.modal("form", form)` gönderilen formu karşılar. ID'si `close:42` olan buton da `close` fonksiyonuna gider, `42`'yi `ctx.argument()` ile alırsın.
- `Commands::with_state(...)` veritabanı bağlantısı gibi kendi verini her fonksiyona `ctx.state` olarak verir.

Botun başka olaylara da ihtiyaç duyuyorsa kendi döngünü yaz, içinden `commands.register(...)` ve `commands.dispatch(...)` çağır. `examples/music_bot.rs` böyle çalışıyor.

## Olayları dinleme

```rust
use jubbio_rs::{Client, Event, Intents};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;
    let mut gateway = client
        .gateway(Intents::GUILDS | Intents::GUILD_MESSAGES)
        .connect();

    while let Some(event) = gateway.next_event().await {
        match event?.parse()? {
            Event::Ready(ready) => println!("Connected to {} servers", ready.guilds.len()),
            Event::MessageCreate(message) => println!("{:?}", message.content),
            _ => {}
        }
    }
    Ok(())
}
```

Heartbeat ve yeniden bağlanma arka planda hallediliyor. Yeniden bağlanınca yeni bir oturum açılır, o yüzden bot çevrimdışıyken olanları kaçırırsın.

`GUILD_MEMBERS`, `GUILD_PRESENCES` ve `MESSAGE_CONTENT` kullanabilmek için Jubbio'nun botunu onaylaması gerekiyor.

Baştan sona çalışan bot örnekleri için `examples/gateway_bot.rs` (`/ping` komutuna cevap verir), `examples/ticket_bot.rs` (butonla özel kanal açan destek botu) ve `examples/music_bot.rs` (ses kanalında dosya çalar) dosyalarına bak. Protokolü kendin yönetmek istersen `GatewayConnection` sana çıplak WebSocket'i verir.

## Dosya gönderme

```rust
use jubbio_rs::{Client, FileUpload};
use serde_json::json;

async fn send_file(client: &Client) -> Result<(), Box<dyn std::error::Error>> {
    let file = FileUpload::new("report.txt", std::fs::read("report.txt")?)
        .content_type("text/plain");
    client
        .rest
        .create_message_with_files("GUILD_ID", "CHANNEL_ID", &json!({ "content": "Report" }), &[file])
        .await?;
    Ok(())
}
```

## Ses

`voice` özelliğini aç. LiveKit'in yerel WebRTC kitaplığını indirip bağladığı için ilk derleme birkaç dakika sürer.

Windows'ta (MSVC) statik C çalışma zamanı da gerekiyor. Cargo bu ayarı bağımlılıklardan almıyor, o yüzden bu repodaki `.cargo/config.toml` dosyasından kendi bot projene kopyala:

```toml
[target.'cfg(all(windows, target_env = "msvc"))']
rustflags = ["-C", "target-feature=+crt-static"]
```

Kitaplığın dosya yolları Windows'un 260 karakter sınırına (`MAX_PATH`) da epey yaklaşıyor. Derleme bir header dosyasını bulamadığını söylerse daha kısa bir hedef klasör ver, mesela `--target-dir C:\jt`.

Bir şey çalmak için:

1. `gateway.sender().join_voice(...)` çağır.
2. `Event::VoiceServerUpdate` olayını bekle ve `VoiceConnection::connect` metoduna ver.
3. `play_pcm` metoduna 48 kHz stereo 16 bit PCM ver. `ffmpeg` çoğu ses dosyasını bu biçime çevirebilir.

`examples/voice_bot.rs` bunların hepsini tek bir dosya için yapıyor:

```bash
cargo run --features voice --example voice_bot -- song.mp3
```

Birden fazla dosya çalacaksan bağlantıyı bir `Player`'a ver. Sıradakileri arka planda çalar:

```rust
let (player, mut events) = Player::new(voice);
player.add(Track::file("My song", "music/song.mp3"));
player.set_volume(0.5);
```

`pause`, `resume`, `skip`, `stop`, `queue` ve `now_playing` de var. Bir parça başlayınca, bitince ya da çalınamayınca `events` haber verir. `Track::file` için `ffmpeg`'in PATH'te olması gerekiyor. Kullanıcıların yazdığı metni ona doğrudan verme, çünkü `ffmpeg` yazdıkları her dosyayı ya da adresi açar.

`examples/music_bot.rs`, `music` klasöründeki dosyaları `/play`, `/queue` ve `/volume` komutlarıyla çalıyor:

```bash
cargo run --features voice --example music_bot
```

## Token'ını kontrol etme

Bu örnek sadece `GET /bot/users/@me` isteği atar. Mesaj göndermez, sunucuda bir şey değiştirmez. PowerShell'de:

```powershell
$env:JUBBIO_TOKEN = "YOUR_BOT_TOKEN"
cargo run --example check_auth
```

Token'ını sohbetlere, kaynak dosyalara, ekran görüntülerine veya herkese açık repolara yapıştırma.

## Uygulama ID'si

Slash komutları uygulama ID'ni ister. `Commands::run` bunu kendisi bulur. Onu kullanmıyorsan ya builder'a `application_id("YOUR_APPLICATION_ID")` ile ver ya da `examples/ticket_bot.rs`'teki gibi `READY` olayından al:

```rust
client.rest.set_application_id(ready.application.id);
```

## Kitaplığı geliştirme

```bash
cargo fmt --all
cargo check --all-targets
cargo test
```

Bir test gerçek gateway'e bağlandığı için normalde atlanıyor. Token göndermiyor:

```bash
cargo test --test gateway -- --ignored
```

## Lisans

MIT. Ayrıntılar [LICENSE](LICENSE) dosyasında.
