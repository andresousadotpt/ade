import type { ChangedFile, Changes, Field } from "../src/protocol.ts";

/** Three fields of a question, with an own answer for the first. */
export const FIELDS: Field[] = [
  {
    key: "database", title: "Database", description: "Where should the orders live?", required: true, type: "choice", default: null, custom: "database_custom",
    options: [{ value: "same", title: "The same database", description: "Nothing new to run" }, { value: "own", title: "A new database", description: "More to look after" }],
  },
  {
    key: "orders", title: "Existing orders", description: "How should existing orders move to the new table?", required: true, type: "choice", default: "copy", custom: null,
    options: [
      { value: "copy", title: "Copy them in the background", description: "The shop stays open. It takes about two deploys." },
      { value: "pause", title: "Copy them during a pause", description: "Simpler, but checkout closes for about 5 minutes." },
      { value: "empty", title: "Start with an empty table", description: "Old orders stay where they are. Reports read both tables." },
    ],
  },
  { key: "tests", title: "Tests", description: "", required: false, type: "text", default: null, maxLength: 200 },
];

const file = (path: string, patch: string, part: Partial<ChangedFile> = {}): ChangedFile => {
  const count = (sign: string) => patch.split("\n").filter((line) => line.startsWith(sign) && !line.startsWith(sign.repeat(3))).length;
  return { path, patch, oldPath: null, status: "changed", added: count("+"), removed: count("-"), binary: false, cut: false, ...part };
};

export const CHANGES: Extract<Changes, { git: true }> = {
  git: true, rev: 1, branch: "fix-login", base: "1a2b3c4", more: 0,
  files: [
    file("src/middleware/auth.ts", `--- a/src/middleware/auth.ts
+++ b/src/middleware/auth.ts
@@ -8,9 +8,15 @@
 import { readSession } from "../session";
${" "}
+const PUBLIC = ["/login", "/signup"];
+
 export async function auth(req, res, next) {
-  const session = await readSession(req);
-  if (!session) {
-    return res.redirect("/login");
+  if (PUBLIC.includes(req.path)) return next();
+
+  const session = await readSession(req);
+  if (!session) {
+    res.clearCookie("session");
+    return res.redirect(303, "/login");
   }
   req.user = session.user;
   next();
 }
`),
    file("test/auth.test.ts", `--- a/test/auth.test.ts
+++ b/test/auth.test.ts
@@ -40,3 +40,7 @@ describe("auth")
 });
${" "}
-it.todo("lets /login through");
+it("lets /login through", async () => {
+  const res = await get("/login", { cookie: "session=old" });
+  expect(res.status).toBe(200);
+});
`),
    file("db/migrations/0042_session_index.sql", `--- /dev/null
+++ b/db/migrations/0042_session_index.sql
@@ -0,0 +1,2 @@
+create index concurrently sessions_token
+  on sessions (token);
`, { status: "added" }),
  ],
};
