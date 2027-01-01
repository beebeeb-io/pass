// Login field words for the languages of Europe. Every text is run through plain() first, then matched with one of the
// rules below; the English words stay in detect.ts and these come with them.

/** Lower-case, no accents, and the letters that NFD does not split. */
export const plain = (s: string) =>
  s.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/ß/g, 'ss').replace(/ł/g, 'l')

/** Says user name or email itself (Dutch, German, French, Spanish, Italian, Portuguese, Polish). */
export const USER =
  /gebruiker|inlog|klantnummer|klantnr|relatienummer|lidnummer|benutzer|nutzername|anmelde|kundennummer|kundennr|zugangsnummer|kennung|identifiant|utilisateur|courriel|numero client|usuario|correo|nombre de usuario|utente|codice cliente|utilizador|uzytkownik/

/** Says password (Dutch, German, French, Spanish, Italian, Portuguese, Polish). */
export const PASSWORD = /wachtwoord|kennwort|mot de passe|motdepasse|mdp|contrasena|senha|palavra.?passe|haslo/

/** Says a new or repeated password. */
export const NEW =
  /nieuw|herhaa?l|bevestig|opnieuw|neues|neue|wiederhol|erneut|bestatig|nouveau|nouvelle|confirme|repet|ressaisi|nueva|repite|nuova|ripeti|conferma|nova|repita|nowe|powtorz|potwierdz/

/** Says a one-time or verification code. */
export const CODE =
  /verificatiecode|eenmalige|inlogcode|bestatigungscode|einmalcode|einmalpasswort|sicherheitscode|code de verification|code de securite|codigo de verificacion|codigo de seguridad|codice di verifica|codigo de verificacao|kod weryfikacyjny/

/** Says something that is not a login field: search, postal, phone, name, discount. */
export const NOT_LOGIN =
  /zoek|suche|recherche|buscar|cerca|szukaj|postcode|\bplz\b|telefoon|telefon|straat|strasse|voornaam|achternaam|vorname|nachname|prenom|nom de famille|apellido|kortingscode|gutschein/
