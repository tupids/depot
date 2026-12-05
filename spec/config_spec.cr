require "./spec_helper"

# src/config.cr
describe "config loading" do
  it "refuses to boot when admin is enabled without an api key" do
    status, log = PatchyTest.run_to_completion do |port|
      PatchyTest.config_yml(port: port, admin_enabled: true, admin_api_key: "")
    end

    status.exit_code.should eq(1)
    log.should contain("admin.api_key cannot be empty")
  end

  it "boots when the admin api is disabled and no key is set" do
    server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port) }

    begin
      server.get("/-/healthz").status_code.should eq(200)
    ensure
      server.stop
    end
  end
end
