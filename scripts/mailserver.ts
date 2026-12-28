// The local mail server for tests and development. Never a real account.
//   bun scripts/mailserver.ts --prepare   download and verify the server, make its certificate
//   bun scripts/mailserver.ts             also run it, with an account that has some mail
import { existsSync, mkdirSync, renameSync, rmSync } from "node:fs";
import { join } from "node:path";

const VERSION = "2.1.19";
const SHA256 = "0c605452f271d1c4e5a8f063f289b52703440f09fc53f9a835819175c15b5be8";
const dir = join(import.meta.dir, "..", ".mailserver");
const jar = join(dir, `greenmail-${VERSION}.jar`);
const store = join(dir, "server.p12");
const cert = join(dir, "server.der");

function run(cmd: string[]) {
  const done = Bun.spawnSync(cmd, { stdout: "pipe", stderr: "pipe" });
  if (!done.success) throw new Error(`${cmd[0]} failed: ${done.stdout}${done.stderr}`);
}

mkdirSync(dir, { recursive: true });
if (!existsSync(jar)) {
  const url = `https://repo1.maven.org/maven2/com/icegreen/greenmail-standalone/${VERSION}/greenmail-standalone-${VERSION}.jar`;
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`Download failed: ${answer.status}`);
  const bytes = await answer.arrayBuffer();
  const sum = new Bun.CryptoHasher("sha256").update(bytes).digest("hex");
  if (sum !== SHA256) throw new Error(`Wrong checksum for ${url}: ${sum}`);
  await Bun.write(jar + ".part", bytes);
  renameSync(jar + ".part", jar);
}
if (!existsSync(store) || !existsSync(cert)) {
  rmSync(store, { force: true });
  const common = ["-keystore", store, "-storepass", "changeit", "-alias", "server"];
  run(["keytool", "-genkeypair", ...common, "-storetype", "PKCS12", "-keyalg", "EC", "-groupname", "secp256r1",
    "-dname", "CN=localhost", "-validity", "800", "-ext", "san=dns:localhost", "-ext", "eku=serverAuth"]);
  run(["keytool", "-exportcert", ...common, "-file", cert]);
}
if (process.argv.includes("--prepare")) process.exit(0);

const server = Bun.spawn(["java", `-Dgreenmail.tls.keystore.file=${store}`, "-Dgreenmail.hostname=127.0.0.1",
  "-Dgreenmail.smtps.port=3465", "-Dgreenmail.imaps.port=3993", "-Dgreenmail.pop3s.port=3995", "-Dgreenmail.smtp.port=3025",
  "-Dgreenmail.users=ann:secret@example.test,bob:secret@example.test", "-jar", jar], { stdout: "ignore", stderr: "inherit" });
process.on("SIGINT", () => server.kill());

/** Plain SMTP to the local server; the app itself never does this. */
async function deliver(mail: string[], to = "ann") {
  for (let i = 0; ; i++) {
    try {
      await new Promise<void>((resolve, reject) => {
        const steps = ["EHLO localhost", ...mail.flatMap((m) => ["MAIL FROM:<seed@example.test>", `RCPT TO:<${to}@example.test>`, "DATA", m.replace(/\r?\n/g, "\r\n") + "\r\n."]), "QUIT"];
        let text = "";
        const socket = Bun.connect({ hostname: "127.0.0.1", port: 3025, socket: {
          data(s, chunk) {
            text += chunk;
            if (!/^\d{3} .*\r\n$/m.test(text)) return;
            if (/^[45]/m.test(text)) return reject(new Error(text));
            text = "";
            const next = steps.shift();
            if (next) s.write(next + "\r\n");
            else { s.end(); resolve(); }
          },
          connectError: (_, e) => reject(e), error: (_, e) => reject(e),
        } });
        socket.catch(reject);
      });
      return;
    } catch (e) {
      if (i > 40) throw e;
      await Bun.sleep(250);
    }
  }
}

// The server listens before it has created its users, and mail for an unknown user would create a clashing one.
for (let up = false; !up; await Bun.sleep(up ? 2000 : 200)) {
  up = await Bun.connect({ hostname: "127.0.0.1", port: 3993, socket: { data() {} } }).then((s) => (s.end(), true), () => false);
}
const at = (hours: number) => new Date(Date.now() - hours * 3600_000).toUTCString().replace("GMT", "+0000");
const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPj/HwADBwIAMCbHYQAAAABJRU5ErkJggg==";
await deliver([
  `From: Tomas Reve <t.reve@example.test>\nTo: Ann <ann@example.test>\nSubject: Lighthouse lens arrives Thursday\nMessage-ID: <1@seed>\nDate: ${at(1)}\nMIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=b\n\n--b\nContent-Type: text/plain; charset=utf-8\n\nThursday, between 10 and 12. The driver needs the loading bay clear.\n\nDetails: https://example.test/lens?id=7\n--b\nContent-Type: text/markdown\nContent-Disposition: attachment; filename="crate.md"\n\n# Crate\n--b--`,
  `From: Fernhill Library <loans@example.test>\nTo: ann@example.test\nSubject: Two books are due on Friday\nMessage-ID: <2@seed>\nDate: ${at(3)}\nMIME-Version: 1.0\nContent-Type: multipart/related; boundary=r\n\n--r\nContent-Type: text/html; charset=utf-8\n\n<style>h1{color:#0b7265}</style><h1>Two books are due</h1><p>Renew them <a href="https://example.test/renew">online</a> or <a href="mailto:loans@example.test">write to us</a>.</p><img src="cid:dot@seed" width="60" height="20" alt="inline"><img src="https://example.test/track.png" alt="remote"><script>document.title="broken"</script>\n--r\nContent-Type: image/png\nContent-ID: <dot@seed>\nContent-Transfer-Encoding: base64\nContent-Disposition: inline\n\n${png}\n--r--`,
  ...Array.from({ length: Number(process.env.SEED ?? 40) }, (_, i) => `From: ${["Priya Nand", "Jonas Lindqvist", "Ines Okafor", "Elin Marsh"][i % 4]} <p${i % 4}@example.test>\nTo: ann@example.test\nSubject: Note ${i + 1}\nMessage-ID: <n${i}@seed>\nDate: ${at(6 + i * 9)}\nContent-Type: text/plain; charset=utf-8\n\nThis is note number ${i + 1}.`),
]);
const talk = (n: number, from: string, text: string) =>
  `From: ${from}\nTo: bob@example.test\nSubject: ${n > 1 ? "Re: " : ""}Boat 4 has a cracked rigger\nMessage-ID: <t${n}@seed>\n${n > 1 ? `In-Reply-To: <t${n - 1}@seed>\nReferences: <t1@seed>\n` : ""}Date: ${at(9 - n)}\nContent-Type: text/${n === 7 ? "html" : "plain"}; charset=utf-8\n\n${n === 7 ? `<p>${text}</p>` : text}`;
await deliver([
  ...["Found it this morning, bow side, second seat.", "Can it wait until Saturday?", "No, please keep it on the rack.", "I can drive it to the workshop.", "You need the trailer key.", "It hangs in the club house.", "Got the key, thank you."]
    .map((text, i) => talk(i + 1, i % 2 ? "Jonas Lindqvist <p1@example.test>" : "Ines Okafor <p2@example.test>", text)),
  `From: Harbour Office <office@example.test>\nTo: bob@example.test\nSubject: Mooring fees 2027\nMessage-ID: <h1@seed>\nDate: ${at(30)}\nContent-Type: text/plain; charset=utf-8\n\nThe fees stay the same.`,
], "bob");
console.log(`Ready. ann@example.test and bob@example.test, password "secret", IMAP localhost:3993, POP3 localhost:3995, SMTP localhost:3465, all TLS.
Start the app with TALARIA_TEST_CA=${cert}`);
await server.exited;
