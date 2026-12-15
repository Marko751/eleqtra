Eleqtra - simulator elektroničkih krugova (Rust + egui)

Razvoj:         cargo run --release
Završni .exe:   cargo build --profile dist   ->  target\dist\eleqtra.exe
Testovi:        cargo test

LOGO: assets\mark.png (znak), assets\wordmark.png (natpis) i assets\logo.png (ikona aplikacije).
Zamijeni datoteke (PNG) i ponovno kompajliraj.

Spremljeni krugovi: Dokumenti\Eleqtra\*.json
Fontovi: IBM Plex Sans i JetBrains Mono (SIL Open Font License).

SIMULACIJA
  Pokreni / Pauza / Stop   upravljanje simulacijom (prije pokretanja se ne vide struje ni mjerenja)
  Idealno                  rezultat odmah, bez topline
  Stvarno                  sat u sekundama, komponente se postupno griju (Rθ, Cθ, najviša temperatura)
                           brzina: 1x (stvarno vrijeme), 10x, 100x, 1000x
  Pregrijavanje            po komponenti: samo upozorenje / otvoreni krug / kratki spoj

ŽICE (stil Multisima: crvene, oštri kutovi; Moderno stil u izborniku Prikaz)
  klik na pin            počni žicu
  klik na prazno mjesto  zavoj
  klik na pin ili žicu   završi (na žici nastaje spojište)
  dvoklik na žicu        nova žica iz te točke
  povuci srednju dionicu pomakni žicu (Z-oblik)
  Esc / desni klik       prekini crtanje
