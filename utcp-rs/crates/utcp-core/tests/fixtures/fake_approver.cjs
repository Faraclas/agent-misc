// Fake approval dialog and approval command for utcp-rs tests. Run as `node fake_approver.cjs`.
//
// As a dialog (`[ask] dialog = ["node", ".../fake_approver.cjs"]`), utcp passes zenity's
// arguments; as a command (`[ask] command = [...]`, FAKE_APPROVER_MODE=command), it gets the
// question as JSON on stdin.
//
// Env: FAKE_APPROVER_ANSWER  what to answer: a button label (dialog) or choice (command) printed
//                            on stdout; `close` exits without an answer; `wait` never answers.
//      FAKE_APPROVER_MODE    `dialog` (default) or `command`.
//      FAKE_APPROVER_LOG     append {argv, stdin} as one JSON line per run.
//      FAKE_APPROVER_PID_FILE  append this process's pid, so tests can check it was stopped.
const fs = require("fs");
const mode = process.env.FAKE_APPROVER_MODE || "dialog";
const answer = process.env.FAKE_APPROVER_ANSWER || "";
if (process.env.FAKE_APPROVER_PID_FILE) {
  fs.appendFileSync(process.env.FAKE_APPROVER_PID_FILE, process.pid + "\n");
}
let input = "";
const finish = () => {
  if (process.env.FAKE_APPROVER_LOG) {
    fs.appendFileSync(
      process.env.FAKE_APPROVER_LOG,
      JSON.stringify({ argv: process.argv.slice(2), stdin: input }) + "\n",
    );
  }
  if (answer === "wait") {
    setInterval(() => {}, 1000);
    return;
  }
  if (answer === "close") process.exit(1);
  process.stdout.write(answer + "\n");
  // zenity exits 1 when an extra button was clicked.
  process.exit(mode === "dialog" ? 1 : 0);
};
if (mode === "command") {
  process.stdin.on("data", (d) => (input += d));
  process.stdin.on("end", finish);
} else {
  finish();
}
