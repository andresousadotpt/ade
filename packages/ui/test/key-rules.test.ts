import { describe, expect, it } from "vitest";
import { keysIn, mixedness, withNames } from "../src/key-rules.ts";

// Every key here is made up. They are put together while the test runs, so that no scanner takes this file for a leak.

const LETTERS = "abcdefghijklmnopqrstuvwxyz";
const HEX = "0123456789abcdef";
const DIGITS = "0123456789";
const MIXED = LETTERS + LETTERS.toUpperCase() + DIGITS;
const BASE32 = `${LETTERS.toUpperCase()}234567`;
let seed = 7;
const some = (from: string, count: number) => Array.from({ length: count }, () => from[(seed = (seed * 48_271) % 2_147_483_647) % from.length]).join("");

const KEYS: [service: string, name: string, key: string][] = [
  ["Anthropic", "ANTHROPIC_API_KEY", `sk-ant-${"api03"}-${some(MIXED, 93)}AA`],
  ["OpenAI", "OPENAI_API_KEY", `sk-${"proj"}-${some(MIXED, 74)}T3BlbkFJ${some(MIXED, 74)}`],
  ["OpenAI", "OPENAI_API_KEY", `sk-${some(MIXED, 20)}T3BlbkFJ${some(MIXED, 20)}`],
  ["AWS", "AWS_ACCESS_KEY_ID", `AK${"IA"}${some(BASE32, 16)}`],
  ["GitHub", "GITHUB_TOKEN", `gh${"p_"}${some(MIXED, 36)}`],
  ["GitHub", "GITHUB_TOKEN", `github${"_pat_"}${some(MIXED, 82)}`],
  ["GitLab", "GITLAB_TOKEN", `glp${"at-"}${some(MIXED, 20)}`],
  ["Google", "GOOGLE_API_KEY", `AI${"za"}${some(MIXED, 35)}`],
  ["Google", "GOOGLE_CLIENT_SECRET", `GOC${"SPX-"}${some(MIXED, 28)}`],
  ["Slack", "SLACK_TOKEN", `xo${"xb-"}${some("123456789", 12)}-${some("123456789", 12)}-${some(MIXED, 24)}`],
  ["Slack", "SLACK_WEBHOOK_URL", `https://hooks.${"slack.com"}/services/T${some(BASE32, 8)}/B${some(BASE32, 10)}/${some(MIXED, 24)}`],
  ["Stripe", "STRIPE_SECRET_KEY", `sk_${"test_"}${some(MIXED, 24)}`],
  ["Stripe", "STRIPE_SECRET_KEY", `rk_${"live_"}${some(MIXED, 99)}`],
  ["Stripe", "STRIPE_WEBHOOK_SECRET", `wh${"sec_"}${some(MIXED, 32)}`],
  ["Twilio", "TWILIO_API_KEY", `S${"K"}${some(HEX, 32)}`],
  ["SendGrid", "SENDGRID_API_KEY", `S${"G."}${some(MIXED, 22)}.${some(MIXED, 43)}`],
  ["Mailgun", "MAILGUN_API_KEY", `ke${"y-"}${some(HEX, 32)}`],
  ["Mailchimp", "MAILCHIMP_API_KEY", `${some(HEX, 32)}-${"us"}12`],
  ["Resend", "RESEND_API_KEY", `r${"e_"}${some(MIXED, 8)}_${some(MIXED, 24)}`],
  ["npm", "NPM_TOKEN", `np${"m_"}${some(MIXED, 36)}`],
  ["PyPI", "PYPI_TOKEN", `pypi-${"AgEIcHlwaS5vcmc"}${some(MIXED, 120)}`],
  ["Hugging Face", "HF_TOKEN", `h${"f_"}${some(LETTERS, 34)}`],
  ["DigitalOcean", "DIGITALOCEAN_TOKEN", `dop${"_v1_"}${some(HEX, 64)}`],
  ["Heroku", "HEROKU_API_KEY", `HRKU-${"AA"}${some(MIXED, 58)}`],
  ["Supabase", "SUPABASE_SECRET_KEY", `sb${"p_"}${some(HEX, 40)}`],
  ["PlanetScale", "PLANETSCALE_TOKEN", `pscale${"_tkn_"}${some(MIXED, 43)}`],
  ["Databricks", "DATABRICKS_TOKEN", `da${"pi"}${some(HEX, 32)}`],
  ["HashiCorp", "VAULT_TOKEN", `hv${"s."}${some(MIXED, 95)}`],
  ["Sentry", "SENTRY_AUTH_TOKEN", `sntry${"u_"}${some(HEX, 64)}`],
  ["Grafana", "GRAFANA_TOKEN", `gl${"sa_"}${some(MIXED, 32)}_${some(HEX, 8)}`],
  ["Linear", "LINEAR_API_KEY", `lin${"_api_"}${some(MIXED, 40)}`],
  ["Notion", "NOTION_TOKEN", `nt${"n_"}${some(DIGITS, 11)}${some(MIXED, 35)}`],
  ["Atlassian", "ATLASSIAN_API_TOKEN", `ATA${"TT3"}${some(MIXED, 186)}`],
  ["Shopify", "SHOPIFY_TOKEN", `shp${"at_"}${some(HEX, 32)}`],
  ["Telegram", "TELEGRAM_BOT_TOKEN", `${some("123456789", 10)}:${"A"}${some(MIXED, 34)}`],
  ["Discord", "DISCORD_TOKEN", `M${some(MIXED, 25)}.${some(MIXED, 6)}.${some(MIXED, 38)}`],
  ["Azure", "AZURE_CLIENT_SECRET", `${some(MIXED, 3)}8${"Q~"}${some(MIXED, 34)}`],
  ["A signed token (JWT)", "ACCESS_TOKEN", `ey${some(MIXED, 34)}.ey${some(MIXED, 80)}.${some(MIXED, 43)}`],
  ["A private key", "PRIVATE_KEY", `-----BEGIN ${"RSA PRIVATE"} KEY-----\n${some(MIXED, 64)}\n${some(MIXED, 64)}\n-----END ${"RSA PRIVATE"} KEY-----`],
];

describe("keys of services", () => {
  it.each(KEYS)("finds a key of %s", (service, name, value) => {
    // In the ways that people write one.
    for (const text of [value, `Use ${value} for this.`, `It is "${value}", and it works`, `(${value})`, `\`${value}\`\n`]) expect(keysIn([text])).toEqual([{ service, name, value }]);
  });
});

describe("other values", () => {
  const password = `q7R${"!"}vK2m${some(MIXED, 6)}9`;

  it("finds an address with a password", () => {
    const address = (kind: string) => `${kind}://app:${password}@db.acme.example:5432/shop`;
    expect(keysIn([`Connect to ${address("postgres")}.`])).toEqual([{ service: "An address with a password", name: "DATABASE_URL", value: address("postgres") }]);
    expect(keysIn([`QUEUE_ADDRESS=${address("amqps")}`])).toMatchObject([{ name: "QUEUE_ADDRESS", value: address("amqps") }]);
    expect(keysIn([address("redis")])).toMatchObject([{ name: "REDIS_URL" }]);
  });

  it("finds a line whose name says that it is secret", () => {
    for (const [line, name] of [
      [`ADMIN_PASSWORD=${password}`, "ADMIN_PASSWORD"], [`export SESSION_SECRET="${password}"`, "SESSION_SECRET"], [`{"apiKey": "${password}"}`, "API_KEY"],
      [`client-secret: '${password}'`, "CLIENT_SECRET"], [`aws_secret_access_key = ${password}`, "AWS_SECRET_ACCESS_KEY"], [`const authToken = "${password}";`, "AUTH_TOKEN"],
      [`https://api.acme.example/items?access_token=${password}&page=2`, "ACCESS_TOKEN"],
    ] as const) expect(keysIn([line]), line).toEqual([{ service: "A value with a secret name", name, value: password }]);
  });

  it("finds what someone calls a password", () => {
    expect(keysIn([`The password is ${password}. Try it`])).toMatchObject([{ name: "PASSWORD", value: password }]);
    expect(keysIn([`my api key is "${password}"`])).toMatchObject([{ name: "API_KEY", value: password }]);
    expect(keysIn(["the password is hunter2"])).toMatchObject([{ value: "hunter2" }]);
  });

  it("takes the name that stands before a key", () => {
    const key = `sk_${"test_"}${some(MIXED, 24)}`;
    expect(keysIn([`BILLING_KEY=${key}`])).toMatchObject([{ service: "Stripe", name: "BILLING_KEY" }]);
    // The server refuses these names.
    expect(keysIn([`NPM_CONFIG_TOKEN=${key}`])).toMatchObject([{ name: "STRIPE_SECRET_KEY" }]);
  });

  it("gives each key its own name, and lists a key once", () => {
    const [a, b] = [some(MIXED, 24), some(MIXED, 24)].map((end) => `sk_${"test_"}${end}`) as [string, string];
    expect(keysIn([`${a} and ${b}`, `again ${a}`])).toEqual([{ service: "Stripe", name: "STRIPE_SECRET_KEY", value: a }, { service: "Stripe", name: "STRIPE_SECRET_KEY_2", value: b }]);
  });
});

describe("what is no key", () => {
  it.each([
    "sk_test_xxxxxxxxxxxx", `STRIPE_KEY=sk_${"test_"}${"x".repeat(24)}`, "API_KEY=your-api-key-here", "API_KEY=<your key 1>", `AK${"IA"}IOSFODNN7EXAMPLE`, "OPENAI_API_KEY=sk-...",
    "postgres://postgres:postgres@localhost:5432/app", "postgres://user:password@localhost/db", "postgres://localhost:5432/app", "postgres://app:$DB_PASSWORD@db/app", "http://127.0.0.1:3000/@me",
    "const token = await getToken(user1);", "const apiKey = process.env.API_KEY2;", "token: string;", "password = hash(input, 12)", "ACCESS_TOKEN=${GITHUB_TOKEN_2}", "token: ${{ secrets.TOKEN_1 }}",
    "The password is wrong", "The token is 32 characters long", "the secret is base64-encoded", "the token is src/auth.ts:23", `NEXT_PUBLIC_API_KEY=pk_${"live_"}51Nabcdefg1234567`, "MAX_TOKEN=1000000000",
    "Fix commit 9fceb02d0ae598e95dc970b74767f19372d61af8", "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=", "id 3f2504e0-4f89-11d3-9a0c-0305e82c3301", "apps/web/src/components/auth/token-form.test.tsx",
    "-----BEGIN PUBLIC KEY-----", "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJ me", "a: b", "",
  ])("leaves %s alone", (text) => expect(keysIn([text])).toEqual([]));

  it("leaves source code alone", async () => {
    // Real code, and a lot of it is about tokens and secrets.
    const files = import.meta.glob(["../src/*.{ts,tsx}", "../../client/src/*.ts"], { query: "?raw", import: "default", eager: true }) as Record<string, string>;
    expect(Object.keys(files).length).toBeGreaterThan(50);
    for (const [path, text] of Object.entries(files)) expect(keysIn([text]), path).toEqual([]);
  });
});

it("puts names in the place of values, the longer one first", () => {
  const names = new Map([["abc", "SHORT"], ["abcdef", "LONG"]]);
  expect(withNames("abcdef abc abcdef", names)).toBe("LONG SHORT LONG");
});

it("knows how mixed a text is", () => {
  expect(mixedness("aaaa")).toBe(0);
  expect(mixedness("abcd")).toBe(2);
});

it("is fast, also for a big text that nearly matches", () => {
  for (const part of ["eyJ", "-----BEGIN PRIVATE KEY-----", "token=", "token=ab1", "token=Zq8!kV2x", "a://b:c", "sk-ant-api03-", "password is ", "AAAA.", `${some(MIXED, 60)} `, "a", "a_KEY", "https://a:", "xoxb-1"]) {
    const text = part.repeat(Math.ceil(200_000 / part.length));
    const before = performance.now();
    keysIn([text]);
    expect(performance.now() - before, part).toBeLessThan(1_000);
  }
  // A value that could be the end of a sentence, and then is not.
  const before = performance.now();
  keysIn([`postgres://ana:${some(MIXED, 20)}@db.example/${".".repeat(200_000)}x`]);
  expect(performance.now() - before).toBeLessThan(1_000);
});
