import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  async rewrites() {
    return [
      {
        source: "/api/proxy/:path*",
        destination: `${process.env.BACKEND_URL ?? "http://localhost:8080"}/v1/:path*`,
      },
    ];
  },
};

export default nextConfig;
