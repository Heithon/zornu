import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Workbench } from "./pages/Workbench";
import "./index.css";

const root = document.getElementById("root");
if (!root) throw new Error("缺少工作台挂载节点 #root");

const client = new QueryClient({
  defaultOptions: { queries: { retry: 1, refetchOnWindowFocus: false, staleTime: 5_000 } },
});

createRoot(root).render(
  <StrictMode>
    <QueryClientProvider client={client}>
      <Workbench />
    </QueryClientProvider>
  </StrictMode>,
);
