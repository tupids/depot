require "./spec_helper"

# src/routing.cr
describe "admin api key guard" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, admin_enabled: true, admin_api_key: "spec-key") }
  after_all { server.stop }

  it "rejects a request without an api key" do
    server.get("/-/api/admin/cachedfiles").status_code.should eq(401)
  end

  it "rejects an empty api key header" do
    server.get("/-/api/admin/cachedfiles", headers: PatchyTest.api_headers("")).status_code.should eq(401)
  end

  it "rejects a wrong api key" do
    server.get("/-/api/admin/cachedfiles", headers: PatchyTest.api_headers("wrong")).status_code.should eq(401)
  end

  it "lets the configured api key through" do
    status = server.get("/-/api/admin/cachedfiles", headers: PatchyTest.api_headers("spec-key")).status_code

    status.should_not eq(401)
  end
end

describe "admin routes when the admin api is disabled" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, admin_enabled: false) }
  after_all { server.stop }

  it "are not mounted" do
    server.get("/-/api/admin/cachedfiles", headers: PatchyTest.api_headers("spec-key")).status_code.should eq(404)
  end
end

describe "rate limits" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, files_per_ip: 1) }
  after_all { server.stop }

  it "allow one upload per ip and reject the next one" do
    data = Bytes.new(64, 'A'.ord.to_u8)

    server.upload([{"one.txt", data}]).status_code.should eq(200)
    server.upload([{"two.txt", data}]).status_code.should eq(401)
  end
end
