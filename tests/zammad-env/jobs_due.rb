# Runs inside the Zammad rails container (zammad-env.sh): how many background jobs (search index updates,
# notifications) are due and not done. The tests start when the seed's jobs are through.
puts "JOBS_DUE=#{Delayed::Job.where('run_at <= ?', Time.zone.now).where(failed_at: nil).count}"
