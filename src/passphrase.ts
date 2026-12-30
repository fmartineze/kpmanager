/** Generador de contraseñas memorables (estilo diceware) para proteger un `.kdbx` exportado. */

// Palabras españolas comunes, en minúscula y sin tildes ni «ñ» (se escriben igual en cualquier teclado).
// Nombres concretos de la vida diaria: fáciles de leer, deletrear y recordar.
const WORDS = [
  "arbol", "barco", "casa", "dedo", "elefante", "fuego", "gato", "hielo", "isla", "jarra",
  "koala", "limon", "mesa", "nube", "oso", "pan", "queso", "rio", "sol", "tigre",
  "uva", "vaca", "yate", "zorro", "abeja", "burro", "campo", "disco", "estrella", "flor",
  "globo", "huevo", "idolo", "jardin", "kiwi", "leon", "mango", "nieve", "ola", "perro",
  "quimica", "raton", "silla", "taza", "unicornio", "valle", "whisky", "yogur", "zapato", "ancla",
  "balon", "coche", "dulce", "enero", "fruta", "gorra", "huerto", "imagen", "jamon", "kilo",
  "llave", "manta", "norte", "olivo", "papel", "quijote", "roca", "sopa", "tenis", "unidad",
  "viento", "xilofono", "yunque", "zanahoria", "abril", "bosque", "cereza", "diamante", "escudo", "faro",
  "granja", "helado", "invierno", "jirafa", "kayak", "lago", "montana", "nogal", "oceano", "pelota",
  "pueblo", "regalo", "sendero", "tambor", "tulipan", "verano", "weekend", "yegua", "zumo", "agua",
  "bota", "cielo", "dragon", "escalera", "fresa", "guante", "hoja", "iman", "juego", "kilometro",
  "libro", "musica", "nombre", "orilla", "puente", "quesillo", "rama", "sueno", "torre", "universo",
  "vela", "wifi", "xenon", "yoga", "zinc", "abeto", "brazo", "calle", "diente", "espejo",
  "farol", "guitarra", "huella", "iglesia", "jugo", "kimono", "letra", "madera", "nave", "ombligo",
  "pino", "quinta", "redondo", "sal", "tierra", "ultimo", "vidrio", "wafle", "yacimiento", "zodiaco",
  "arena", "botella", "cartero", "duende", "espuma", "fosforo", "gaviota", "hormiga", "isleta", "jaula",
  "kilobyte", "laguna", "mariposa", "nata", "oliva", "palmera", "quesadilla", "rueda", "semilla", "trueno",
  "utensilio", "vecino", "walkie", "yoyo", "zarpa", "amigo", "barrio", "cueva", "diadema", "espada",
  "fantasma", "gigante", "huerta", "invento", "joya", "kiosco", "lamina", "mochila", "navegante", "oasis",
  "pirata", "quimera", "robot", "silbato", "tornado", "urraca", "vampiro", "wasabi", "yoda", "zombi",
];

function secureIndex(max: number): number {
  const buf = new Uint32Array(1);
  let v: number;
  const limit = Math.floor(0xffffffff / max) * max;
  do {
    crypto.getRandomValues(buf);
    v = buf[0];
  } while (v >= limit);
  return v % max;
}

function pick<T>(arr: T[]): T {
  return arr[secureIndex(arr.length)];
}

const cap = (w: string) => w.charAt(0).toUpperCase() + w.slice(1);

/** Una contraseña de `words` palabras al azar unidas por `-`, con un número de dos cifras al final. */
export function generatePassphrase(words = 4): string {
  const chosen = Array.from({ length: words }, () => pick(WORDS));
  const n = secureIndex(100).toString().padStart(2, "0");
  return [...chosen.map(cap), n].join("-");
}

/** Una contraseña de caracteres al azar, sin los que se confunden al leerlos (0/O, 1/l/I). */
export function generatePassword(length = 20): string {
  const sets = ["abcdefghijkmnopqrstuvwxyz", "ABCDEFGHJKLMNPQRSTUVWXYZ", "23456789", "!#$%&*+-=?@_"];
  const all = sets.join("");
  for (;;) {
    const out = Array.from({ length }, () => all[secureIndex(all.length)]).join("");
    // Que tenga de todo: hay servicios que lo exigen.
    if (sets.every((s) => [...out].some((c) => s.includes(c)))) return out;
  }
}

/** Bits de entropía aproximados de una contraseña generada con {@link generatePassphrase}. */
export function passphraseEntropy(words = 4): number {
  return Math.log2(WORDS.length) * words + Math.log2(100);
}

/** Estimación simple (no criptográfica) de la entropía de un texto cualquiera, para un medidor de fuerza. */
export function estimateEntropy(value: string): number {
  if (!value) return 0;
  let pool = 0;
  if (/[a-z]/.test(value)) pool += 26;
  if (/[A-Z]/.test(value)) pool += 26;
  if (/[0-9]/.test(value)) pool += 10;
  if (/[^A-Za-z0-9]/.test(value)) pool += 32;
  return value.length * Math.log2(Math.max(pool, 2));
}

export type Strength = "weak" | "fair" | "good" | "strong";

export function strengthOf(bits: number): Strength {
  if (bits < 40) return "weak";
  if (bits < 60) return "fair";
  if (bits < 80) return "good";
  return "strong";
}
