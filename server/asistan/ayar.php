<?php
// Asistanin ayarlari. Bu dosyayi yalnizca sunucuda duzenle, kimseye gonderme.
return [
    // Claude Console'dan alinan anahtar (sk-ant-...). Tirnaklarin arasina yaz.
    'anahtar' => '',

    // Yapay zekaya bir ayda en fazla harcanacak tutar, USD. Dolunca asistan
    // ay sonuna kadar musteriyi WhatsApp'a yonlendirir.
    'aylik_usd' => 20.0,

    // Bir gunde en fazla harcanacak tutar, USD. Biri kotuye kullanirsa butun
    // ayin parasi tek gunde bitmesin diye.
    'gunluk_usd' => 3.0,

    // Bir programin (kurulumun) ayda baslatabilecegi sohbet.
    'aylik_sohbet' => 20,

    // Ayni internet baglantisindan bir gunde baslatilabilecek sohbet.
    'baglanti_gunluk_sohbet' => 30,

    // Bir sohbette yapay zekaya en fazla kac kez sorulabilir.
    'sohbet_istek' => 40,
];
