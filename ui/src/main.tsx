import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { ContractPage } from "./pages/ContractPage";
import { CredentialPrompt } from "./pages/CredentialPrompt";
import "./index.css";

const root = document.getElementById("root");
if (!root) throw new Error("缺少工作台挂载节点 #root");

createRoot(root).render(
  <StrictMode>
    <ContractPage />
    <CredentialPrompt />
  </StrictMode>,
);
