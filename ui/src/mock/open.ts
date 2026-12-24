import rules from "../../wasm/kanz-mock.wasm?url";
import { compile } from "../store/rules";
import { sampleStore } from "./sample";

export const openMock = async () => (await sampleStore(await compile(rules))).store;
