// juicy-mcp-go: servidor MCP por stdio que traduce herramientas juicy.* al
// daemon Rust juicy-bridge. Solo escribe JSON-RPC en stdout; los avisos van a
// stderr para no contaminar el protocolo.
package main

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"os"

	"juicy-gateway/internal/bridge"
	"juicy-gateway/internal/config"
	"juicy-gateway/internal/mcp"
)

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintf(os.Stderr, "juicy-mcp-go: %v\n", err)
		os.Exit(1)
	}
}

func run(args []string) error {
	cfg, err := config.Parse(args)
	if errors.Is(err, config.ErrHelp) {
		fmt.Fprintln(os.Stderr, config.Help("juicy-mcp-go"))
		return nil
	}
	if err != nil {
		return err
	}

	server := mcp.New(bridge.New(cfg.BridgeHost, cfg.BridgePort))
	ctx := context.Background()
	scanner := bufio.NewScanner(os.Stdin)
	// Un snapshot completo del daemon cabe holgadamente en 8 MiB.
	scanner.Buffer(make([]byte, 64*1024), 8*1024*1024)
	out := bufio.NewWriter(os.Stdout)
	for scanner.Scan() {
		line := scanner.Bytes()
		if len(line) == 0 {
			continue
		}
		response := server.Handle(ctx, line)
		if response == nil {
			continue
		}
		if _, err := out.Write(append(response, '\n')); err != nil {
			return err
		}
		if err := out.Flush(); err != nil {
			return err
		}
	}
	if err := scanner.Err(); err != nil {
		return fmt.Errorf("leyendo stdin: %w", err)
	}
	return nil
}
