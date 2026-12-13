import json
from http.server import HTTPServer, SimpleHTTPRequestHandler


def serve(routes):
    """Serve each route's answer as JSON, and every other path as a file from this folder."""

    class App(SimpleHTTPRequestHandler):
        def do_GET(self):
            route = routes.get(self.path)
            if route is None:
                return super().do_GET()
            body = json.dumps(route()).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body)

    HTTPServer(("127.0.0.1", 8000), App).serve_forever()
