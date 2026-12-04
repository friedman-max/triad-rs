// The benchmark contract on Go net/http and pgx (one INSERT or SELECT per request).
package main

import (
	"context"
	"encoding/json"
	"log"
	"net/http"
	"os"
	"strings"
	"unicode/utf8"

	"github.com/jackc/pgx/v5/pgxpool"
)

type createBody struct {
	Create *struct {
		Title string `json:"title"`
	} `json:"Create"`
}

type task struct {
	ID      string `json:"id"`
	Title   string `json:"title"`
	Status  string `json:"status"`
	Version int    `json:"version"`
}

func problem(w http.ResponseWriter, status int, code, detail string) {
	w.Header().Set("content-type", "application/problem+json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(map[string]any{"status": status, "code": code, "detail": detail})
}

func main() {
	cfg, err := pgxpool.ParseConfig(os.Getenv("DATABASE_URL"))
	if err != nil {
		log.Fatal(err)
	}
	cfg.MaxConns = 10
	pool, err := pgxpool.NewWithConfig(context.Background(), cfg)
	if err != nil {
		log.Fatal(err)
	}
	mux := http.NewServeMux()
	mux.HandleFunc("GET /health", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("content-type", "application/json")
		w.Write([]byte(`{"status":"ok"}`))
	})
	mux.HandleFunc("POST /tasks/{id}/commands", func(w http.ResponseWriter, r *http.Request) {
		var body createBody
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil || body.Create == nil {
			problem(w, 400, "invalid_command", "send {\"Create\":{\"title\":...}}")
			return
		}
		title := strings.TrimSpace(body.Create.Title)
		if n := utf8.RuneCountInString(title); n == 0 || n > 200 {
			problem(w, 422, "task.invalid_title", "title must be 1 to 200 characters")
			return
		}
		t := task{ID: r.PathValue("id"), Title: title, Status: "Open", Version: 1}
		tag, err := pool.Exec(r.Context(),
			"INSERT INTO bench_tasks (id, title, status, version) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
			t.ID, t.Title, t.Status, t.Version)
		if err != nil {
			problem(w, 503, "store_unavailable", err.Error())
			return
		}
		if tag.RowsAffected() == 0 {
			problem(w, 409, "task.already_exists", "use a new id")
			return
		}
		w.Header().Set("content-type", "application/json")
		json.NewEncoder(w).Encode(t)
	})
	mux.HandleFunc("GET /tasks/{id}", func(w http.ResponseWriter, r *http.Request) {
		var t task
		err := pool.QueryRow(r.Context(),
			"SELECT id, title, status, version FROM bench_tasks WHERE id = $1", r.PathValue("id")).
			Scan(&t.ID, &t.Title, &t.Status, &t.Version)
		if err != nil {
			problem(w, 404, "not_found", "no such task")
			return
		}
		w.Header().Set("content-type", "application/json")
		json.NewEncoder(w).Encode(t)
	})
	port := os.Getenv("PORT")
	if port == "" {
		port = "8080"
	}
	log.Fatal(http.ListenAndServe("127.0.0.1:"+port, mux))
}
