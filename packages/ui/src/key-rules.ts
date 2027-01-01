import { nameProblem } from "./variables.ts";

// Finds keys in a message before it is sent. Nothing leaves the page for it. It can miss keys.
// Most rules are from gitleaks, changed for JavaScript: see LICENSE-gitleaks.

export type FoundKey = { value: string; /** Whose key it is. */ service: string; /** A name for the variable. */ name: string };

/** The service, a name for the variable, the key, and how mixed its characters must be at least. The first group is the key, or all of it. */
type Rule = [service: string, name: string, key: RegExp, mixed?: number];

const RULES: Rule[] = [
  ["Anthropic", "ANTHROPIC_API_KEY", /\bsk-ant-[a-z]+\d\d-[\w-]{80,200}/g, 3],
  ["OpenAI", "OPENAI_API_KEY", /\bsk-(?:(?:proj|svcacct|admin)-[\w-]{58,74}T3BlbkFJ[\w-]{58,74}|[a-zA-Z0-9]{20}T3BlbkFJ[a-zA-Z0-9]{20})(?![\w-])/g, 3],
  ["AWS", "AWS_ACCESS_KEY_ID", /\b(?:A3T[A-Z0-9]|AKIA|ASIA|ABIA|ACCA)[A-Z2-7]{16}\b/g, 3],
  ["GitHub", "GITHUB_TOKEN", /\b(?:gh[pousr]_[0-9a-zA-Z]{36}|github_pat_\w{82})/g, 3],
  ["GitLab", "GITLAB_TOKEN", /\b(?:glpat-[\w-]{20,}|glptt-[0-9a-f]{40})/g, 3],
  ["Google", "GOOGLE_API_KEY", /\bAIza[\w-]{35}(?![\w-])/g, 4],
  ["Google", "GOOGLE_CLIENT_SECRET", /\bGOCSPX-[\w-]{28}(?![\w-])/g, 3],
  ["Slack", "SLACK_TOKEN", /\b(?:xoxb-\d{10,13}-\d{10,13}[a-zA-Z0-9-]*|xox[pe](?:-\d{10,13}){3}-[a-zA-Z0-9-]{28,34}|xox[os]-\d+-\d+-\d+-[a-fA-F\d]+|xapp-\d-[A-Z0-9]+-\d+-[a-z0-9]+)/gi, 2],
  ["Slack", "SLACK_WEBHOOK_URL", /(?:https?:\/\/)?hooks\.slack\.com\/(?:services|workflows|triggers)\/[A-Za-z0-9+/]{43,56}/g, 3],
  ["Stripe", "STRIPE_SECRET_KEY", /\b(?:sk|rk)_(?:test|live|prod)_[a-zA-Z0-9]{10,250}/g, 2],
  ["Stripe", "STRIPE_WEBHOOK_SECRET", /\bwhsec_[a-zA-Z0-9+/]{24,64}={0,2}/g, 3],
  ["Twilio", "TWILIO_API_KEY", /\bSK[0-9a-fA-F]{32}\b/g, 3],
  ["SendGrid", "SENDGRID_API_KEY", /\bSG\.[\w=.-]{66}(?![\w-])/g, 3],
  ["Mailgun", "MAILGUN_API_KEY", /\bkey-[a-f0-9]{32}\b/g, 3],
  ["Mailchimp", "MAILCHIMP_API_KEY", /\b[a-f0-9]{32}-us\d\d?\b/g, 3],
  ["Resend", "RESEND_API_KEY", /\bre_[a-zA-Z0-9]{6,12}_[a-zA-Z0-9]{20,32}\b/g, 3],
  ["npm", "NPM_TOKEN", /\bnpm_[a-zA-Z0-9]{36}\b/g, 2],
  ["PyPI", "PYPI_TOKEN", /\bpypi-AgEIcHlwaS5vcmc[\w-]{50,1000}/g, 3],
  ["RubyGems", "RUBYGEMS_API_KEY", /\brubygems_[a-f0-9]{48}\b/g, 2],
  ["Hugging Face", "HF_TOKEN", /\bhf_[a-zA-Z]{34}\b/g, 2],
  ["Perplexity", "PERPLEXITY_API_KEY", /\bpplx-[a-zA-Z0-9]{48}\b/g, 4],
  ["DigitalOcean", "DIGITALOCEAN_TOKEN", /\bdo[oprt]_v1_[a-f0-9]{64}\b/g, 3],
  ["Cloudflare", "CLOUDFLARE_API_KEY", /\bcloudflare[\w.-]{0,20}["']?\s{0,3}[:=]\s{0,3}["']?([a-zA-Z0-9_-]{40})(?![\w-])/gi, 3],
  ["Heroku", "HEROKU_API_KEY", /\bHRKU-AA[\w-]{58}(?![\w-])/g, 4],
  ["Fly.io", "FLY_API_TOKEN", /\b(?:fo1_[\w-]{43}|fm1[ar]_[a-zA-Z0-9+/]{100,}={0,3}|fm2_[a-zA-Z0-9+/]{100,}={0,3})/g, 4],
  ["Supabase", "SUPABASE_SECRET_KEY", /\b(?:sbp_[a-f0-9]{40}|sb_secret_[\w-]{31,})/g, 3],
  ["PlanetScale", "PLANETSCALE_TOKEN", /\bpscale_(?:tkn|pw|oauth)_[\w=.-]{32,64}/g, 3],
  ["Databricks", "DATABRICKS_TOKEN", /\bdapi[a-f0-9]{32}(?:-\d)?\b/g, 3],
  ["HashiCorp", "VAULT_TOKEN", /\bhvs\.[\w-]{90,120}/g, 3.5],
  ["HashiCorp", "TFE_TOKEN", /\b[a-zA-Z0-9]{14}\.atlasv1\.[\w=-]{60,70}/g, 3.5],
  ["Pulumi", "PULUMI_ACCESS_TOKEN", /\bpul-[a-f0-9]{40}\b/g, 2],
  ["Doppler", "DOPPLER_TOKEN", /\bdp\.(?:pt|st|ct)\.(?:[\w-]{1,40}\.)?[a-zA-Z0-9]{40,44}\b/g, 2],
  ["Sentry", "SENTRY_AUTH_TOKEN", /\b(?:sntryu_[a-f0-9]{64}|sntrys_eyJ[a-zA-Z0-9+/=]{40,400}_[a-zA-Z0-9+/]{43})/g, 3.5],
  ["Grafana", "GRAFANA_TOKEN", /\b(?:glc_[A-Za-z0-9+/]{32,400}={0,3}|glsa_[A-Za-z0-9]{32}_[A-Fa-f0-9]{8})/g, 3],
  ["New Relic", "NEW_RELIC_API_KEY", /\bNRAK-[A-Za-z0-9]{27}\b/g, 3],
  ["Linear", "LINEAR_API_KEY", /\blin_api_[a-zA-Z0-9]{40}\b/g, 2],
  ["Notion", "NOTION_TOKEN", /\bntn_\d{11}[A-Za-z0-9]{35}\b/g, 4],
  ["Atlassian", "ATLASSIAN_API_TOKEN", /\bATATT3[\w=-]{186}/g, 3.5],
  ["Postman", "POSTMAN_API_KEY", /\bPMAK-[a-fA-F0-9]{24}-[a-fA-F0-9]{34}\b/g, 3],
  ["Shopify", "SHOPIFY_TOKEN", /\bshp(?:at|ca|pa|ss)_[a-fA-F0-9]{32}\b/g, 2],
  ["Square", "SQUARE_ACCESS_TOKEN", /\b(?:EAAA|sq0atp-|sq0csp-)[\w-]{22,60}(?![\w-])/g, 3],
  ["Telegram", "TELEGRAM_BOT_TOKEN", /\b\d{8,16}:A[\w-]{34}(?![\w-])/g, 3],
  ["Discord", "DISCORD_TOKEN", /\b[MNO][\w-]{23,25}\.[\w-]{6}\.[\w-]{27,38}(?![\w-])/g, 3.5],
  ["Azure", "AZURE_CLIENT_SECRET", /(?<![\w~.-])[a-zA-Z0-9_~.]{3}\dQ~[\w~.-]{31,34}(?![\w~-])/g, 3],
  ["1Password", "OP_SERVICE_ACCOUNT_TOKEN", /\bops_eyJ[a-zA-Z0-9+/]{250,}={0,3}/g, 4],
  ["1Password", "ONEPASSWORD_SECRET_KEY", /\bA3-[A-Z0-9]{6}-(?:[A-Z0-9]{11}|[A-Z0-9]{6}-[A-Z0-9]{5})(?:-[A-Z0-9]{5}){3}\b/g, 3.8],
  ["age", "AGE_SECRET_KEY", /\bAGE-SECRET-KEY-1[QPZRY9X8GF2TVDW0S3JN54KHCE6MUA7L]{58}/g],
];

const PRIVATE_KEY: Rule = ["A private key", "PRIVATE_KEY", /-----BEGIN[ A-Z0-9_-]{0,100}PRIVATE KEY(?: BLOCK)?-----[^-]{64,20000}-----END[ A-Z0-9_-]{0,100}PRIVATE KEY(?: BLOCK)?-----/g];
const SIGNED_TOKEN: Rule = ["A signed token (JWT)", "ACCESS_TOKEN", /\bey[a-zA-Z0-9]{17,}\.ey[\w/\\-]{17,}\.[\w/\\-]{10,}={0,2}/g, 3];

/** Words that stand in the place of a key in examples. */
const EXAMPLE = /your|example|change.?me|placeholder|dummy|redacted|replace|insert|todo|\*\*\*|\.\.\.|x{6}|<|>|here$|^123456|abcdefgh/i;
/** A name that says that its value is secret, at its end. */
const SECRET_NAME = /(?:SECRETS?|TOKEN|PASSWORD|PASSWD|PASSPHRASE|CREDENTIALS?|(?:API|ACCESS|SECRET|PRIVATE|AUTH|ENCRYPTION|SIGNING|MASTER|ADMIN|SERVICE|SERVICE_ROLE)_?KEY|_PASS|_PWD|^PWD|^PASS|_DSN|_AUTH)(?:_\d+)?$/;
const PUBLIC_NAME = /PUBLIC|PUBLISHABLE|CSRF|NEXT_PAGE|CANCEL|MAX_|COUNT/;
/** `NAME=value`, and the same as JSON, YAML or code. It only looks ahead at the value, because that can hold another name. */
const LINE = /(?<![\w.$-])([A-Za-z][\w-]{1,80})["']?[ \t]{0,3}(?::=|=>|[=:])[ \t]{0,3}(?="([^"\n]{8,4096})"|'([^'\n]{8,4096})'|`([^`\n]{8,4096})`|([^\s"'`]{8,1024}))/g;
const SAID = /\b(password|passphrase|passwort|api[ -]?key|secret[ -]?key|access[ -]?key|token|secret)[ \t]{1,3}(?:is|was)[ \t]{0,3}:?[ \t]{0,3}(["'`]?)([^\s"'`]{6,200})\2/gi;
/** Code that gets a value, and not the value itself. */
const CODE = /^(?:\$|%|\{|process\.|import\.|os\.|env[.([]|ENV\[|Deno\.|Bun\.|await\b|new\b|func)|[([]/;
const PATH = /^(?:\.{0,2}\/|~\/)|^[\w./-]+\.[a-z]{1,5}(?::\d+)*$/;
const ADDRESS = /\b([a-z][a-z0-9+.-]{1,30}):\/\/([^\s:@/'"`<>]{0,200}):([^\s@/'"`<>]{1,400})@[^\s'"`<>)\]},]+/gi;
/** What everybody has on their own computer. */
const USUAL = new Set(["password", "pass", "postgres", "mysql", "root", "admin", "secret", "user", "test", "testing", "guest", "minio", "minioadmin", "docker", "dev", "development", "local", "localhost", "example", "redis", "mongo"]);
const ADDRESSES: [RegExp, string][] = [[/^(?:postgres|mysql|maria|mongo|cockroach|sqlserver|mssql)/, "DATABASE_URL"], [/^redis|^valkey/, "REDIS_URL"], [/^amqp/, "AMQP_URL"], [/^smtp/, "SMTP_URL"]];

/** So much of a value says how mixed it is. A text can have a long value at each of many places. */
const LOOKED_AT = 256;
const counts = new Uint16Array(65_536);
/** How mixed the characters are, in bits for each one. Words and repeated letters have few. */
export function mixedness(text: string): number {
  const length = Math.min(text.length, LOOKED_AT);
  for (let i = 0; i < length; i++) counts[text.charCodeAt(i)]!++;
  let bits = 0;
  for (let i = 0; i < length; i++) {
    const count = counts[text.charCodeAt(i)]!;
    // Each character once, and then the counts are empty again for the next text.
    if (count > 0) bits -= (count / length) * Math.log2(count / length);
    counts[text.charCodeAt(i)] = 0;
  }
  return bits;
}

const upper = (name: string) => name.replace(/([a-z\d])([A-Z])/g, "$1_$2").replace(/[\s.-]+/g, "_").toUpperCase();
/** From the end, because a rule would start again at each of many dots. */
function trimmed(value: string): string {
  let end = value.length;
  while (end > 0 && ".,;:)]}".includes(value[end - 1]!)) end--;
  return value.slice(0, end);
}
/** An own rule needs more than a word: a digit or a sign that no word has. */
const looksSecret = (value: string, mixed: number) =>
  /[\d!@#$%^&*+=/?]/.test(value) && mixedness(value) >= mixed && !CODE.test(value) && !PATH.test(value) && !EXAMPLE.test(value) && !/^\d+$/.test(value);

/** The keys in some texts, each one once, in the order of the texts. */
export function keysIn(texts: readonly string[]): FoundKey[] {
  const found = new Map<string, FoundKey>();
  for (const text of texts) for (const key of keysInOne(text)) if (!found.has(key.value)) found.set(key.value, key);
  const names = new Set<string>();
  return [...found.values()].map((key) => {
    let { name } = key;
    for (let i = 2; names.has(name); i++) name = `${key.name}_${i}`;
    names.add(name);
    return { ...key, name };
  });
}

function keysInOne(text: string): FoundKey[] {
  const found: (FoundKey & { start: number; end: number })[] = [];
  const add = (start: number, value: string, service: string, name: string) => {
    const end = start + value.length;
    if (!found.some((other) => start < other.end && other.start < end)) found.push({ start, end, value, service, name });
  };
  const byRule = ([service, name, key, mixed = 0]: Rule) => {
    for (const match of text.matchAll(key)) {
      const value = match[1] ?? match[0];
      if (mixedness(value) < mixed || /EXAMPLE$/.test(value) || /x{6}/i.test(value)) continue;
      const start = match.index + match[0].lastIndexOf(value);
      add(start, value, service, nameBefore(text, start) ?? name);
    }
  };
  byRule(PRIVATE_KEY);
  for (const match of text.matchAll(ADDRESS)) {
    const [whole, kind, user, password] = match as unknown as [string, string, string, string];
    if (USUAL.has(password.toLowerCase()) || password === user || CODE.test(password) || EXAMPLE.test(password)) continue;
    const name = ADDRESSES.find(([start]) => start.test(kind.toLowerCase()))?.[1] ?? "SERVICE_URL";
    add(match.index, trimmed(whole), "An address with a password", nameBefore(text, match.index) ?? name);
  }
  for (const rule of RULES) byRule(rule);
  byRule(SIGNED_TOKEN);
  let after = 0;
  for (const match of text.matchAll(LINE)) {
    // Inside of a value that was found.
    if (match.index < after) continue;
    const [whole, given] = match as unknown as [string, string];
    const name = upper(given);
    if (!SECRET_NAME.test(name) || PUBLIC_NAME.test(name)) continue;
    const quoted = match[2] ?? match[3] ?? match[4];
    const inAddress = /[?&]/.test(text[match.index - 1] ?? "");
    const value = quoted ?? trimmed(inAddress ? match[5]!.split("&")[0]! : match[5]!);
    if (value.length < 8 || !looksSecret(value, 2.8)) continue;
    const start = match.index + whole.length + (quoted === undefined ? 0 : 1);
    after = start + value.length;
    add(start, value, "A value with a secret name", usable(name) ?? "SECRET_KEY");
  }
  for (const match of text.matchAll(SAID)) {
    const value = trimmed(match[3]!);
    if (value.length < 6 || /^(?:base|sha|md|utf|bcrypt|argon|\d+[a-z]?$|\d+-)/i.test(value) || !looksSecret(value, 2.5)) continue;
    add(match.index + match[0].lastIndexOf(value), value, "A value with a secret name", upper(match[1]!));
  }
  return found.sort((a, b) => a.start - b.start).map(({ value, service, name }) => ({ value, service, name }));
}

const usable = (name: string): string | undefined => (nameProblem(name) === undefined ? name : undefined);
/** In `NAME=key`, the user gave it a name already. */
function nameBefore(text: string, start: number): string | undefined {
  const name = /(?<![\w.$-])([A-Z][A-Z\d]*_[A-Z\d_]{1,80}) {0,3}[=:] {0,3}["'`]?$/.exec(text.slice(Math.max(0, start - 120), start))?.[1];
  return name && usable(name);
}

/** Puts names in the place of values. A longer value goes first, because it can hold a shorter one. */
export function withNames(text: string, names: ReadonlyMap<string, string>): string {
  let next = text;
  for (const [value, name] of [...names].sort(([a], [b]) => b.length - a.length)) next = next.split(value).join(name);
  return next;
}
