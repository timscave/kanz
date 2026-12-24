/*
 * Uses the app as a person does, with the real server and page: exits with 0, or says what went
 * wrong. dev.mjs runs it on the source tree. The variables are in app.mjs.
 */
import { keyboard } from "./keyboard.mjs";

try {
  await keyboard();
} catch (error) {
  console.error(error);
  process.exitCode = 1;
}
// A window left open by a failure would keep this process.
process.exit();
