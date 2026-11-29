// juicy-api: servidor HTTP local (127.0.0.1) y proxy WebSocket de los
// state_changed del daemon Rust juicy-bridge.
package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"os"
	"os/signal"
	"syscall"

	"juicy-gateway/internal/api"
	"juicy-gateway/internal/bridge"
	"juicy-gateway/internal/config"
)

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintf(os.Stderr, "juicy-api: %v\n", err)
		os.Exit(1)
	}
}

func run(args []string) error {
	cfg, err := config.Parse(args)
	if errors.Is(err, config.ErrHelp) {
		fmt.Fprintln(os.Stderr, config.Help("juicy-api"))
		return nil
	}
	if err != nil {
		return err
	}

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	server := api.New(cfg, bridge.New(cfg.BridgeHost, cfg.BridgePort))
	go server.StartPushPump(ctx)

	log.Printf("juicy-api escuchando en %s (daemon %s)", cfg.APIAddr(), cfg.BridgeAddr())
	return server.ListenAndServe(ctx, cfg.APIAddr())
}
