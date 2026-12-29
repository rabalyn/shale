# Run by `forge-env.sh up gitlab` inside the GitLab container (`gitlab-rails runner`): two personal access tokens of the root user, a writer (scope api) and a reader
# (scope read_api), printed as `WRITER=<token>` and `READER=<token>` for forge-env.sh, which keeps them in .work/tokens.env (mode 600). The tokens belong to this
# throw-away server on 127.0.0.1 and are deleted with it by `forge-env.sh reset`.
user = User.find_by_username('root')
abort('no root user') unless user
settings = Gitlab::CurrentSettings.current_application_settings
settings.update!(signup_enabled: false, usage_ping_enabled: false, default_project_visibility: Gitlab::VisibilityLevel::PRIVATE)
stamp = Time.now.to_i
{ 'WRITER' => [:api], 'READER' => [:read_api] }.each do |label, scopes|
  token = user.personal_access_tokens.create!(name: "#{label.downcase}-#{stamp}", scopes: scopes, expires_at: 300.days.from_now)
  puts "#{label}=#{token.token}"
end
